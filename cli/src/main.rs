use anyhow::{Context, Result, ensure};
use ortam::{HELP, destination, shell_words, ssh, valid_id};
use std::{
    env, fs,
    io::Write,
    os::unix::process::CommandExt,
    path::PathBuf,
    process::{Command, ExitCode},
};
const CONNECT: &str = "No server selected. Run ortam connect SSH_ALIAS.";

fn selection() -> Result<PathBuf> {
    Ok(PathBuf::from(env::var_os("HOME").context("set HOME")?).join(".config/ortam/controller"))
}

fn remote(host: &str, args: &[String]) -> Result<Command> {
    destination(host)?;
    let mut cmd = ssh(host, args);
    cmd.arg(format!(
        "ORTAM_REMOTE=1 PATH=\"$PATH:$HOME/.local/bin\" env -u ORTAM_CONTROLLER ortam {}",
        shell_words(args)
    ));
    Ok(cmd)
}

fn connect(args: &[String]) -> Result<ExitCode> {
    ensure!(
        env::var_os("ORTAM_CONTROLLER").is_none(),
        "unset ORTAM_CONTROLLER first"
    );
    let path = selection()?;
    if args[0] == "disconnect" {
        ensure!(args.len() == 1, "ortam disconnect");
        if path.try_exists()? {
            fs::remove_file(path)?;
        }
        return Ok(ExitCode::SUCCESS);
    }
    match args {
        [_] => println!("{}", selected()?),
        [_, host] => {
            let probe = remote(host, &["inspect".into(), "base".into()])?
                .stderr(std::process::Stdio::inherit())
                .output()?;
            ensure!(probe.status.success(), "could not inspect base on {host}");
            let record: serde_json::Value =
                serde_json::from_slice(&probe.stdout).context("invalid reply from server")?;
            ensure!(
                record["name"] == "base"
                    && record["error"].is_null()
                    && record["id"].as_str().is_some_and(valid_id),
                "expected base on {host}"
            );
            let dir = path.parent().context("missing configuration directory")?;
            fs::create_dir_all(dir)?;
            let mut file = tempfile::NamedTempFile::new_in(dir)?;
            writeln!(file, "{host}")?;
            file.persist(path)?;
            println!("Connected to {host}");
        }
        _ => anyhow::bail!("ortam connect [SSH_ALIAS] | disconnect"),
    }
    Ok(ExitCode::SUCCESS)
}

fn selected() -> Result<String> {
    let path = selection()?;
    ensure!(path.try_exists()?, "{CONNECT}");
    let host = fs::read_to_string(path)?;
    let host = host.trim_end();
    destination(host)?;
    Ok(host.to_owned())
}

fn controller() -> Result<String> {
    match env::var_os("ORTAM_CONTROLLER") {
        Some(host) => host.into_string().ok().context("invalid controller"),
        None => selected(),
    }
}

fn main() -> Result<ExitCode> {
    let args: Vec<_> = env::args().skip(1).collect();
    if args.is_empty() || args == ["--help"] || args == ["-h"] {
        println!("ortam connect [SSH_ALIAS] | disconnect\nortam mcp NAME@ID\n{HELP}");
        return Ok(ExitCode::SUCCESS);
    }
    if args == ["--version"] {
        println!("ortam {}", env!("CARGO_PKG_VERSION"));
        return Ok(ExitCode::SUCCESS);
    }
    ensure!(
        env::var_os("ORTAM_REMOTE").is_none() && env::var_os("ORTAM_FLEET_STORE").is_none(),
        "SSH destination has no Ortam server"
    );
    match args.as_slice() {
        [cmd, ..] if cmd == "connect" || cmd == "disconnect" => connect(&args),
        [cmd, pin] if cmd == "mcp" => ortam::mcp::serve(controller()?, pin),
        [cmd, ..] if cmd == "mcp" => anyhow::bail!("ortam mcp NAME@ID"),
        [cmd, op] if cmd == "api" => ortam::request::local(op, controller().map(Some)),
        [cmd, ..]
            if matches!(
                cmd.as_str(),
                "server" | "install" | "status" | "serve" | "recover" | "pack" | "import"
            ) =>
        {
            anyhow::bail!("Use ortamd on the server for administration.")
        }
        _ => {
            let host = controller()?;
            ortam::computer(&args, Some(&host), |args| {
                ensure!(
                    matches!(
                        args[0].as_str(),
                        "ls" | "ps"
                            | "inspect"
                            | "delete"
                            | "fork"
                            | "up"
                            | "exec"
                            | "save"
                            | "stop"
                            | "suspend"
                            | "run"
                            | "__connect"
                    ),
                    "{}",
                    HELP
                );
                Err(remote(&host, args)?.exec().into())
            })
        }
    }
}
