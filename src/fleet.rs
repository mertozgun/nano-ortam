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
    ensure!(cmd != "import", "import the image on a runner");
    if matches!(cmd, "run" | "saves") {
        return choose(hosts);
    }
    ensure!(
        matches!(
            cmd,
            "up" | "resume"
                | "exec"
                | "terminal"
                | "__target"
                | "__connect"
                | "fork"
                | "template"
                | "save"
                | "stop"
                | "suspend"
        ),
        "{}",
        session::HELP
    );
    let name = args.get(1).context(session::HELP)?;
    session::valid(name)?;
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
    let (pooled, targets, remote) = if let Some(host) = env::var_os("ORTAM_CONTROLLER") {
        ensure!(!args[0].starts_with('-'), "expected a command");
        (
            false,
            host.into_string()
                .map_err(|_| anyhow::anyhow!("invalid controller"))?,
            args,
        )
    } else if let Some(pool) = env::var_os("ORTAM_POOL") {
        let remote = match args {
            [flag, rest @ ..] if flag == "--controller" => rest,
            _ => args,
        };
        ensure!(!remote.is_empty(), "{}", session::HELP);
        (
            true,
            pool.into_string()
                .map_err(|_| anyhow::anyhow!("invalid pool"))?,
            remote,
        )
    } else {
        return Ok(None);
    };
    if pooled {
        let home = env::var_os("ORTAM_HOME").context("set ORTAM_HOME on the controller")?;
        let root = Path::new(&home);
        ensure!(
            root.is_absolute() && root.join("owners").is_dir(),
            "set an absolute ORTAM_HOME with an existing owners directory"
        );
    }
    let hosts: Vec<_> = targets.split(',').collect();
    ensure!(pooled || hosts.len() == 1, "expected one controller");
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
        for result in rows {
            match result {
                Ok(list) => {
                    for row in list.lines() {
                        writeln!(std::io::stdout(), "{row}")?;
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
    let tty = remote[0] == "terminal" && std::io::stdin().is_terminal();
    let entry = if !pooled {
        "ortam --controller"
    } else {
        "ortam"
    };
    let status = ssh(&host, tty)
        .arg(format!("{entry} {}", shell_words(remote)))
        .status()?;
    Ok(Some(ExitCode::from(status.code().unwrap_or(255) as u8)))
}
