use crate::{
    clean,
    disk::{Entry, Head, Phase},
    session,
    store::Store,
};
use anyhow::{Context, Result, ensure};
use rayon::prelude::*;
use std::{
    env,
    io::Write,
    os::unix::process::CommandExt,
    process::{Command, ExitCode},
};

pub(crate) fn shell_words(args: &[String]) -> String {
    args.iter()
        .map(|s| format!("'{}'", s.replace('\'', "'\"'\"'")))
        .collect::<Vec<_>>()
        .join(" ")
}

fn ssh(host: &str, args: &[String]) -> Command {
    let mut cmd = Command::new("ssh");
    clean(&mut cmd).args([
        "-oForwardAgent=no",
        "-oBatchMode=yes",
        "-oConnectTimeout=5",
        "-oServerAliveInterval=10",
        "-oServerAliveCountMax=3",
        if session::tty(args) { "-t" } else { "-T" },
        "--",
        host,
    ]);
    if !matches!(args[0].as_str(), "exec" | "run" | "__connect") {
        cmd.stdin(std::process::Stdio::null());
    }
    cmd
}

fn destination(host: &str) -> Result<()> {
    ensure!(
        !host.is_empty()
            && !host.starts_with('-')
            && host
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"._-:@".contains(&b)),
        "invalid SSH destination {host:?}"
    );
    Ok(())
}

pub fn member_store(store: &str) -> String {
    format!("{}-{store}", env!("CARGO_PKG_VERSION"))
}

fn command(host: &str, store: &str, args: &[String]) -> Result<Command> {
    let store = member_store(store);
    if host == "." {
        let mut cmd = Command::new(env::current_exe()?);
        cmd.env_remove("ORTAM_POOL")
            .env("ORTAM_RUNNER", host)
            .env("ORTAM_FLEET_STORE", store)
            .args(args);
        return Ok(cmd);
    }
    let mut cmd = ssh(host, args);
    cmd.arg(format!(
        "ORTAM_RUNNER={host} ORTAM_FLEET_STORE={store} PATH=\"$PATH:$HOME/.local/bin\" ortam {}",
        shell_words(args)
    ));
    Ok(cmd)
}

pub fn query(host: &str, store: &str, args: &[String]) -> Result<String> {
    let out = command(host, store, args)?.output()?;
    ensure!(
        out.status.success(),
        "{host}: {}",
        String::from_utf8_lossy(&out.stderr).trim()
    );
    Ok(String::from_utf8(out.stdout)?)
}

pub fn apply(host: &str, store: &str, args: &[String]) -> Result<()> {
    ensure!(
        command(host, store, args)?.status()?.success(),
        "{host}: {} unconfirmed",
        args[0]
    );
    Ok(())
}

pub fn owner<'a>(pool: &[&'a str], head: &Head) -> Result<&'a str> {
    pool.iter()
        .copied()
        .find(|&host| Some(host) == head.runner())
        .context("claim outside pool, fence the runner before disk recovery")
}

pub fn place<'a>(
    pool: &[&'a str],
    store: &str,
    phase: &Phase,
    count: usize,
    memory: u32,
) -> Result<Vec<&'a str>> {
    use aes_gcm::aead::{OsRng, rand_core::RngCore};
    if pool.is_empty() {
        return Ok(vec![]);
    }
    let mut order = pool.to_vec();
    order.rotate_left(OsRng.next_u32() as usize % pool.len());
    let mut places = Vec::new();
    for group in order.chunks(count.max(2)) {
        let mut loads: Vec<_> = group
            .par_iter()
            .filter_map(|&host| {
                let text = query(host, store, &["__probe".into()])
                    .map_err(|e| eprintln!("{e}"))
                    .ok()?;
                let mut rows = text.lines();
                let profile = rows.next()?;
                if let Phase::Suspended(img) = phase
                    && profile != img.machine
                {
                    return None;
                }
                let used = rows.try_fold(0u64, |total, row| {
                    total.checked_add(row.split('\t').nth(1)?.parse().ok()?)
                })?;
                Some((used, host))
            })
            .collect();
        if loads.is_empty() {
            continue;
        }
        for _ in 0..count {
            let (used, host) = loads.iter_mut().min_by_key(|(used, _)| *used).unwrap();
            places.push(*host);
            *used = used.saturating_add(u64::from(memory));
        }
        return Ok(places);
    }
    anyhow::bail!(
        "no reachable compatible runner, check the pool or recover disk only after fencing"
    )
}

pub fn route(args: &[String]) -> Result<ExitCode> {
    if let Some(host) = env::var_os("ORTAM_CONTROLLER") {
        ensure!(!args[0].starts_with('-'), "expected a command");
        let host = host.to_str().context("invalid controller")?;
        destination(host)?;
        return Err(ssh(host, args)
            .arg(format!(
                "PATH=\"$PATH:$HOME/.local/bin\" ortam {}",
                shell_words(args)
            ))
            .exec()
            .into());
    }
    let Some(pool) = env::var_os("ORTAM_POOL") else {
        return session::dispatch(args, &[]);
    };
    let hosts: Vec<_> = pool.to_str().context("invalid pool")?.split(',').collect();
    for host in &hosts {
        destination(host)?;
    }
    let home = session::home()?;
    let store = Store::open(&home, false)?;
    let realm = store.identity()?;
    let host = match args {
        [cmd] if cmd == "ps" => {
            let rows: Vec<_> = hosts
                .par_iter()
                .map(|host| query(host, &realm, args))
                .collect();
            for list in rows.iter().flatten() {
                std::io::stdout().write_all(list.as_bytes())?;
            }
            for error in rows.iter().filter_map(|row| row.as_ref().err()) {
                eprintln!("{error}");
            }
            ensure!(rows.iter().all(Result::is_ok), "incomplete pool listing");
            return Ok(ExitCode::SUCCESS);
        }
        [cmd, ..]
            if matches!(
                cmd.as_str(),
                "ls" | "inspect" | "delete" | "fork" | "recover"
            ) =>
        {
            return session::dispatch(args, &hosts);
        }
        [cmd, _, _, flag, ..] if cmd == "save" && flag == "--request" => {
            return session::dispatch(args, &hosts);
        }
        [cmd, ..] if cmd == "run" => place(&hosts, &realm, &Phase::Stopped, 1, 0)?[0],
        [cmd, key, ..]
            if matches!(
                cmd.as_str(),
                "up" | "exec" | "save" | "stop" | "suspend" | "__connect"
            ) =>
        {
            let entry = Entry::read(&store, key)?;
            let head = entry.head();
            if matches!(head.phase, Phase::Running { .. }) {
                owner(&hosts, head)?
            } else if cmd == "up" {
                place(&hosts, &realm, &head.phase, 1, 0)?[0]
            } else {
                return session::dispatch(args, &[]);
            }
        }
        _ => anyhow::bail!("{}", session::HELP),
    };
    Err(command(host, &realm, args)?.exec().into())
}
