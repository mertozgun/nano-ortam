mod access;
pub mod mcp;
pub mod request;
use anyhow::{Result, ensure};
use std::{
    env,
    io::IsTerminal,
    os::unix::process::CommandExt,
    process::{Child, Command, ExitCode},
};

pub const HELP: &str =
    "ortam up NAME [--new] [--memory MiB] [--cpus N] [--internet | --offline] [--json]
ortam exec NAME [--tty] -- COMMAND ... | exec NAME
ortam read NAME PATH | write NAME PATH < FILE
ortam preview NAME PORT | desktop NAME watch|control
ortam ps | inspect NAME [--live] | delete NAME[@ID] ...
ortam save NAME[@ID] COPY [--json] | stop NAME
ortam save NAME@ID COPY --request KEY [--json]
ortam suspend NAME
ortam fork NAME [--internet | --offline] CHILD ... [--json]
ortam run NAME [--discard] [--internet | --offline] -- COMMAND ...
ortam ls | api OPERATION < request.json";

pub fn clean(cmd: &mut std::process::Command) -> &mut std::process::Command {
    for key in [
        "AWS_ACCESS_KEY_ID",
        "AWS_SECRET_ACCESS_KEY",
        "AWS_SESSION_TOKEN",
        "ORTAM_KEY_FILE",
    ] {
        cmd.env_remove(key);
    }
    cmd
}
pub struct ChildGuard(pub Child);
impl Drop for ChildGuard {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

pub fn valid(name: &str) -> Result<()> {
    ensure!(
        (1..=128).contains(&name.len())
            && !name.starts_with(['.', '-'])
            && name
                .bytes()
                .all(|c| (c.is_ascii_lowercase() || c.is_ascii_digit()) || b"._-".contains(&c)),
        "invalid name {name:?}"
    );
    Ok(())
}
pub fn valid_id(id: &str) -> bool {
    id.len() == 32 && id.bytes().all(|c| c.is_ascii_hexdigit())
}

pub fn target(arg: &str) -> Result<(&str, Option<&str>)> {
    let (name, id) = match arg.split_once('@') {
        Some((name, id)) => {
            ensure!(valid_id(id), "invalid computer id");
            (name, Some(id))
        }
        None => (arg, None),
    };
    valid(name)?;
    Ok((name, id))
}

pub fn tty(args: &[String]) -> bool {
    matches!(args, [cmd, _, flag, ..] if cmd=="exec" && flag=="--tty")
        && std::io::stdin().is_terminal()
}

pub fn shell_words(args: &[String]) -> String {
    args.iter()
        .map(|s| format!("'{}'", s.replace('\'', "'\"'\"'")))
        .collect::<Vec<_>>()
        .join(" ")
}

pub fn ssh(host: &str, args: &[String]) -> Command {
    let mut cmd = Command::new("ssh");
    clean(&mut cmd).args([
        "-oForwardAgent=no",
        "-oBatchMode=yes",
        "-oConnectTimeout=5",
        "-oServerAliveInterval=10",
        "-oServerAliveCountMax=3",
        if tty(args) { "-t" } else { "-T" },
        "--",
        host,
    ]);
    if !matches!(args[0].as_str(), "exec" | "run" | "__connect") {
        cmd.stdin(std::process::Stdio::null());
    }
    cmd
}

pub fn destination(host: &str) -> Result<()> {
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

pub fn client_command(program: impl AsRef<std::ffi::OsStr>, host: Option<&str>) -> Command {
    let mut cmd = Command::new(program);
    if let Some(host) = host {
        cmd.env("ORTAM_CONTROLLER", host);
    }
    cmd
}

pub fn computer(
    args: &[String],
    host: Option<&str>,
    route: impl FnOnce(&[String]) -> Result<ExitCode>,
) -> Result<ExitCode> {
    match args {
        [cmd, rest @ ..] if cmd == "desktop" => Err(client_command("sh", host)
            .env("BIN", env::current_exe()?)
            .args(["-c", include_str!("../../desktop.sh"), "desktop"])
            .args(rest)
            .exec()
            .into()),
        _ => access::client(args, host, route),
    }
}
