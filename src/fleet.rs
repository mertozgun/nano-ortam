use crate::{clean, session};
use anyhow::{Context, Result, ensure};
use rayon::prelude::*;
use std::{
    env, fs,
    io::Write,
    os::unix::process::CommandExt,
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
    if matches!(cmd, "run" | "ls" | "inspect") {
        return choose(hosts);
    }
    ensure!(
        matches!(
            cmd,
            "up" | "exec" | "__connect" | "fork" | "template" | "save" | "stop" | "suspend"
        ),
        "{}",
        session::HELP
    );
    let name = args.get(1).context(session::HELP)?;
    session::valid(name)?;
    let path = session::home()?.join("owners");
    let start = cmd == "up";
    let template = format!(".template-{name}");
    let from_template = cmd == "fork" && args.get(2).is_some_and(|s| s == "--from-template");
    let host = match fs::read_to_string(path.join(if from_template { &template } else { name })) {
        Ok(host) => host,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound && cmd == "fork" && !from_template => {
            choose(hosts)?
        }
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
        let (_, children, _) = session::branches(name, &args[2..])?;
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
    if cmd == "template"
        && let Ok(owner) = fs::read_to_string(path.join(&template))
    {
        ensure!(owner == host, "template belongs to another runner");
    }
    if start || cmd == "fork" {
        fs::File::open(path)?.sync_all()?;
    }
    Ok(host)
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

pub fn route(args: &[String]) -> Result<ExitCode> {
    let (host, entry, remote) = if let Some(host) = env::var_os("ORTAM_CONTROLLER") {
        ensure!(!args[0].starts_with('-'), "expected a command");
        let host = host.to_str().context("invalid controller")?;
        destination(host)?;
        (host.to_owned(), "ortam --controller", args)
    } else if let Some(pool) = env::var_os("ORTAM_POOL") {
        let home = env::var_os("ORTAM_HOME").context("set ORTAM_HOME on the controller")?;
        let root = Path::new(&home);
        ensure!(
            root.is_absolute() && root.join("owners").is_dir(),
            "set an absolute ORTAM_HOME with an existing owners directory"
        );
        let hosts: Vec<_> = pool.to_str().context("invalid pool")?.split(',').collect();
        for host in &hosts {
            destination(host)?;
        }
        let remote = match args {
            [flag, rest @ ..] if flag == "--controller" => rest,
            _ => args,
        };
        ensure!(!remote.is_empty(), "{}", session::HELP);
        if let [cmd, names @ ..] = remote
            && cmd == "delete"
            && !names.is_empty()
        {
            for name in names {
                session::target(name)?;
            }
            for arg in names {
                let (name, _) = session::target(arg)?;
                let guard = session::lock(root, name)?;
                guard.lock()?;
                let record = root.join("owners").join(name);
                let host = if record.try_exists()? {
                    fs::read_to_string(&record)?
                } else {
                    choose(&hosts)?
                };
                ensure!(
                    hosts.contains(&host.as_str()),
                    "owner of {name} is outside this pool"
                );
                ensure!(
                    ssh(&host, false)
                        .arg(format!("ortam delete '{arg}'"))
                        .status()?
                        .success(),
                    "deletion of {name} unconfirmed"
                );
                if record.try_exists()? {
                    fs::remove_file(record)?;
                    fs::File::open(root.join("owners"))?.sync_all()?;
                }
            }
            return Ok(ExitCode::SUCCESS);
        }
        if remote == ["ps"] {
            let rows: Vec<_> = hosts.par_iter().map(|host| probe(host)).collect();
            for list in rows.iter().flatten() {
                std::io::stdout().write_all(list.as_bytes())?;
            }
            for error in rows.iter().filter_map(|row| row.as_ref().err()) {
                eprintln!("{error}");
            }
            ensure!(rows.iter().all(Result::is_ok), "incomplete pool listing");
            return Ok(ExitCode::SUCCESS);
        }
        if let [cmd, name, rest @ ..] = remote
            && matches!(
                cmd.as_str(),
                "up" | "suspend" | "fork" | "template" | "stop"
            )
        {
            let mut names = vec![name];
            if cmd == "fork" {
                names.extend(session::branches(name, rest)?.1);
                names.sort_unstable();
            }
            let mut guards = Vec::new();
            for id in names {
                let guard = session::lock(root, id)?;
                guard.lock()?;
                guards.push(guard);
            }
            let host = owner(&hosts, remote)?;
            let status = ssh(&host, false)
                .arg(format!("ortam {}", shell_words(remote)))
                .status()?;
            if status.success() && matches!(cmd.as_str(), "suspend" | "stop" | "template") {
                let path = root.join("owners");
                if cmd == "template" {
                    ensure!(
                        bind(&path, &format!(".template-{name}"), &host)? == host,
                        "template placement conflict"
                    );
                } else {
                    fs::remove_file(path.join(name))?;
                }
                fs::File::open(path)?.sync_all()?;
            }
            return Ok(ExitCode::from(status.code().unwrap_or(255) as u8));
        }
        (owner(&hosts, remote)?, "ortam", remote)
    } else {
        return session::dispatch(args);
    };
    Err(ssh(&host, session::tty(remote))
        .arg(format!("{entry} {}", shell_words(remote)))
        .exec()
        .into())
}
