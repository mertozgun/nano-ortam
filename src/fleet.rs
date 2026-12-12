use anyhow::{Context, Result, ensure};
use std::{
    io::{IsTerminal, Write},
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
    cmd.args([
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

fn probe(host: &str, requested: Option<&str>) -> Result<(u64, String)> {
    let output = ssh(host, false).arg("ortam ps").output()?;
    ensure!(
        output.status.success(),
        "ps failed ({}): {}",
        output.status,
        String::from_utf8_lossy(&output.stderr).trim()
    );
    let rows = String::from_utf8(output.stdout)?;
    let mut memory = 0u64;
    for row in rows.lines() {
        let mut fields = row.split('\t');
        let name = fields.next().context("missing name")?;
        ensure!(Some(name) != requested, "{name} already exists");
        let mib = fields.next().context("missing memory column")?.parse()?;
        memory = memory.checked_add(mib).context("invalid memory total")?;
    }
    Ok((memory, rows))
}

pub fn route(args: &[String]) -> Result<Option<ExitCode>> {
    let Some(mode) = args
        .first()
        .filter(|s| matches!(s.as_str(), "--host" | "--pool"))
    else {
        return Ok(None);
    };
    ensure!(args.len() >= 3, "usage: ortam {mode} HOST COMMAND ...");
    let hosts = &args[1];
    let remote = &args[2..];
    let pooled = mode == "--pool";
    ensure!(pooled || !hosts.contains(','), "--host expects one runner");
    for host in hosts.split(',') {
        ensure!(
            !host.is_empty()
                && !host.starts_with('-')
                && host
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"._-:@".contains(&b)),
            "invalid SSH destination {host:?}"
        );
    }
    let host = if pooled {
        let list = remote == ["ps"];
        ensure!(
            list || (remote[0] == "up" && remote.len() > 1),
            "--pool supports ps and up NAME"
        );
        let mut best = None;
        let mut failed = false;
        for host in hosts.split(',') {
            match probe(host, remote.get(1).map(String::as_str)) {
                Ok((_, rows)) if list => {
                    for row in rows.lines() {
                        writeln!(std::io::stdout(), "{host}\t{row}")?;
                    }
                }
                Ok((memory, _)) => {
                    if best.is_none_or(|(used, _)| memory < used) {
                        best = Some((memory, host));
                    }
                }
                Err(error) => {
                    failed = true;
                    let _ = writeln!(std::io::stderr(), "{host}: {error}");
                }
            }
        }
        if list {
            ensure!(!failed, "incomplete pool listing");
            return Ok(Some(ExitCode::SUCCESS));
        }
        let (_, host) = best.context("no eligible runners")?;
        writeln!(std::io::stderr(), "Runner: {host}")?;
        host
    } else {
        hosts.as_str()
    };
    let tty = remote[0] == "ssh" && std::io::stdin().is_terminal();
    let status = ssh(host, tty)
        .arg(format!("ortam {}", shell_words(remote)))
        .status()?;
    Ok(Some(ExitCode::from(status.code().unwrap_or(255) as u8)))
}
