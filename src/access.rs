use crate::fleet;
use anyhow::{Result, bail, ensure};
use std::{
    env,
    io::{self, IsTerminal, Seek, Write},
    net::{Shutdown, TcpListener},
    process::{ExitCode, Stdio},
    sync::Arc,
};

const WRITE: &str = r#"
tmp=$(mktemp -- "$1.XXXXXXXX")
trap 'rm -f -- "$tmp"' EXIT
cat > "$tmp"
test "$(wc -c < "$tmp")" = "$2" || { echo 'incomplete write' >&2; exit 1; }
if test -f "$1" && ! test -L "$1"; then chmod --reference="$1" -- "$tmp"; fi
mv -fT -- "$tmp" "$1"
case "$1" in
  */*) parent=${1%/*} ;;
  *) parent=. ;;
esac
sync -f -- "${parent:-/}"
"#;

const SHELL: &str = "if command -v tmux >/dev/null; then exec tmux new-session -A -s main; fi
echo 'Temporary shell. Install tmux to reconnect.' >&2
exec bash -l";

pub fn client(args: &[String]) -> Result<ExitCode> {
    let host = fleet::controller()?;
    let route = |args: &[String]| fleet::route(host.as_deref(), args);
    match args {
        [cmd, name] if cmd == "exec" => {
            ensure!(
                io::stdin().is_terminal(),
                "expected -- COMMAND or a terminal"
            );
            route(&["exec", name, "--tty", "--", "sh", "-c", SHELL].map(String::from))
        }
        [cmd, name, path] if cmd == "read" => {
            ensure!(!path.is_empty(), "expected a file path");
            rustix::stdio::dup2_stdin(std::fs::File::open("/dev/null")?)?;
            let path = if path == "-" { "./-" } else { path };
            route(&["exec", name, "--", "cat", "--", path].map(String::from))
        }
        [cmd, name, path] if cmd == "write" => {
            ensure!(!path.is_empty(), "expected a file path");
            let mut file = tempfile::tempfile()?;
            let size = io::copy(&mut io::stdin().lock(), &mut file)?;
            file.rewind()?;
            rustix::stdio::dup2_stdin(file)?;
            let bytes = size.to_string();
            let command = [
                "exec", name, "--", "sh", "-ec", WRITE, "write", path, &bytes,
            ];
            route(&command.map(String::from))
        }
        [cmd, name, port] if cmd == "preview" => preview(host.as_deref(), name, port),
        _ => route(args),
    }
}

fn relay(reader: &mut dyn io::Read, writer: &mut dyn io::Write) {
    let _ = io::copy(reader, writer);
}

fn preview(host: Option<&str>, name: &str, port: &str) -> Result<ExitCode> {
    ensure!(port.parse::<u16>()? > 0, "expected port 1..65535");
    let exe = env::current_exe()?;
    let mut target = fleet::client_command(&exe, host);
    target.env_remove("ORTAM_PREVIEW_PATH");
    let result = target.args(["__connect", name]).output()?;
    ensure!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr).trim()
    );
    let id = String::from_utf8(result.stdout)?;
    ensure!(
        crate::session::valid_id(id.trim()),
        "invalid preview target"
    );
    let listener = TcpListener::bind(("127.0.0.1", 0))?;
    writeln!(
        std::io::stdout(),
        "http://{}{}",
        listener.local_addr()?,
        env::var("ORTAM_PREVIEW_PATH").unwrap_or_default()
    )?;
    let slots = Arc::new(());
    for stream in listener.incoming() {
        let socket = stream?;
        if Arc::strong_count(&slots) > 32 {
            continue;
        }
        let slot = slots.clone();
        let mut child = fleet::client_command(&exe, host)
            .env_remove("ORTAM_PREVIEW_PATH")
            .args(["__connect", name, port, id.trim()])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()?;
        std::thread::spawn(move || {
            let _slot = slot;
            let mut input = child.stdin.take().unwrap();
            let mut output = child.stdout.take().unwrap();
            std::thread::scope(|s| {
                let mut reader = &socket;
                s.spawn(move || relay(&mut reader, &mut input));
                relay(&mut output, &mut &socket);
                drop(output);
                let _ = socket.shutdown(Shutdown::Both);
            });
            let _ = child.wait();
        });
    }
    bail!("preview closed")
}
