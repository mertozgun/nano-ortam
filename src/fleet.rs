use crate::{clean, session};
use anyhow::{Context, Result, ensure};
use rayon::prelude::*;
use std::{
    env, fs,
    io::{IsTerminal, Write},
    path::Path,
    process::{Command, ExitCode},
};

pub(crate) fn shell_words(args: &[String]) -> String {
    args.iter()
        .map(|s| format!("'{}'", s.replace('\'', "'\"'\"'")))
        .collect::<Vec<_>>()
        .join(" ")
}

fn ssh(host: &str, tty: bool) -> Command {
    let mut cmd = Command::new("ssh");
    clean(&mut cmd).args([
        "-oForwardAgent=no",
        "-oBatchMode=yes",
        "-oConnectTimeout=5",
        "-oServerAliveInterval=10",
        "-oServerAliveCountMax=3",
        if tty { "-t" } else { "-T" },
        "--",
        host,
    ]);
    cmd
}

fn probe(host: &str) -> Result<String> {
    let output = ssh(host, false).arg("ortam ps").output()?;
    ensure!(
        output.status.success(),
        "{host}: {}",
        String::from_utf8_lossy(&output.stderr).trim()
    );
    Ok(String::from_utf8(output.stdout)?)
}

fn choose(hosts: &[&str]) -> Result<String> {
    use aes_gcm::aead::{OsRng, rand_core::RngCore};
    let start = OsRng.next_u32() as usize % hosts.len();
    let mut order = hosts.to_vec();
    order.rotate_left(start);
    for pair in order.chunks(2) {
        let loads = pair
            .par_iter()
            .filter_map(|&host| {
                let rows = probe(host).map_err(|e| eprintln!("{e}")).ok()?;
                let used = rows.lines().try_fold(0u64, |total, row| {
                    total.checked_add(row.split('\t').nth(1)?.parse().ok()?)
                })?;
                Some((used, host))
            })
            .min_by_key(|(used, _)| *used);
        if let Some((_, host)) = loads {
            return Ok(host.to_owned());
        }
    }
    anyhow::bail!("no reachable runners")
}

fn pooled_name(name: &str) -> Result<()> {
    session::valid(name)?;
    ensure!(
        !name.bytes().any(|b| b.is_ascii_uppercase()),
        "use lowercase environment names in a pool"
    );
    Ok(())
}

fn bind(path: &Path, name: &str, host: &str) -> Result<String> {
    let target = path.join(name);
    let mut tmp = tempfile::NamedTempFile::new_in(path)?;
    tmp.write_all(host.as_bytes())?;
    tmp.as_file().sync_all()?;
    match tmp.persist_noclobber(&target) {
        Ok(_) => Ok(host.to_owned()),
        Err(e) if e.error.kind() == std::io::ErrorKind::AlreadyExists => {
            Ok(fs::read_to_string(target)?)
        }
        Err(e) => Err(e.into()),
    }
}

fn owner(hosts: &[&str], args: &[String]) -> Result<String> {
    let cmd = args[0].as_str();
    ensure!(
        cmd != "import",
        "import the image on an explicit runner with --host"
    );
    if matches!(cmd, "run" | "saves") {
        return choose(hosts);
    }
    ensure!(
        matches!(
            cmd,
            "up" | "resume" | "exec" | "ssh" | "fork" | "template" | "save" | "stop" | "suspend"
        ),
        "{}",
        session::HELP
    );
    let name = args.get(1).context(session::HELP)?;
    pooled_name(name)?;
    let path = session::home()?.join("owners");
    let start = matches!(cmd, "up" | "resume");
    let host = match fs::read_to_string(path.join(name)) {
        Ok(host) => host,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound && start => {
            bind(&path, name, &choose(hosts)?)?
        }
        Err(e) => return Err(e).with_context(|| format!("no readable owner for {name}")),
    };
    ensure!(
        hosts.contains(&host.as_str()),
        "owner of {name} is outside this pool"
    );
    if cmd == "fork" {
        let (_, children) = session::branches(name, &args[2..])?;
        for child in children {
            pooled_name(child)?;
            if let Ok(owner) = fs::read_to_string(path.join(child)) {
                ensure!(owner == host, "{child} belongs to another runner");
            }
        }
        for child in children {
            ensure!(
                bind(&path, child, &host)? == host,
                "{child} belongs to another runner"
            );
        }
    }
    if start || cmd == "fork" {
        fs::File::open(path)?.sync_all()?;
    }
    Ok(host)
}

pub fn route(args: &[String]) -> Result<Option<ExitCode>> {
    #[derive(PartialEq)]
    enum Target {
        Runner,
        Controller,
        Pool,
    }
    if args.is_empty() || matches!(args, [flag] if flag=="--help" || flag=="-h") {
        return Ok(None);
    }
    let (target, targets, remote) = match args {
        _ if env::var_os("ORTAM_CONTROLLER").is_some() => {
            ensure!(
                !args[0].starts_with("--"),
                "unset ORTAM_CONTROLLER for direct administration"
            );
            (Target::Controller, env::var("ORTAM_CONTROLLER")?, args)
        }
        [flag, rest @ ..] if flag == "--controller" => {
            ensure!(!rest.is_empty(), "{}", session::HELP);
            (
                Target::Pool,
                env::var("ORTAM_POOL").context("configure the controller pool")?,
                rest,
            )
        }
        [flag, ..] if flag == "--pool" || flag == "--host" => {
            ensure!(args.len() >= 3, "{}", session::HELP);
            (
                if flag == "--pool" {
                    Target::Pool
                } else {
                    Target::Runner
                },
                args[1].clone(),
                &args[2..],
            )
        }
        _ if env::var_os("ORTAM_POOL").is_some() => (Target::Pool, env::var("ORTAM_POOL")?, args),
        _ => return Ok(None),
    };
    let pooled = target == Target::Pool;
    if pooled {
        let home = env::var_os("ORTAM_HOME").context("set ORTAM_HOME on the controller")?;
        let root = Path::new(&home);
        ensure!(
            root.is_absolute() && root.join("owners").is_dir(),
            "set an absolute ORTAM_HOME with an existing owners directory"
        );
    }
    let hosts: Vec<_> = targets.split(',').collect();
    ensure!(pooled || hosts.len() == 1, "--host expects one runner");
    for host in &hosts {
        ensure!(
            !host.is_empty()
                && !host.starts_with('-')
                && host
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"._-:@".contains(&b)),
            "invalid SSH destination {host:?}"
        );
    }
    if pooled && remote == ["ps"] {
        let rows: Vec<_> = hosts.par_iter().map(|host| probe(host)).collect();
        let mut complete = true;
        for (host, result) in hosts.iter().zip(rows) {
            match result {
                Ok(list) => {
                    for row in list.lines() {
                        writeln!(std::io::stdout(), "{host}\t{row}")?;
                    }
                }
                Err(e) => {
                    complete = false;
                    eprintln!("{e}");
                }
            }
        }
        ensure!(complete, "incomplete pool listing");
        return Ok(Some(ExitCode::SUCCESS));
    }
    let host = if pooled {
        owner(&hosts, remote)?
    } else {
        targets
    };
    let tty = remote[0] == "ssh" && std::io::stdin().is_terminal();
    let entry = if target == Target::Controller {
        "ortam --controller"
    } else {
        "ortam"
    };
    let status = ssh(&host, tty)
        .arg(format!("{entry} {}", shell_words(remote)))
        .status()?;
    Ok(Some(ExitCode::from(status.code().unwrap_or(255) as u8)))
}
