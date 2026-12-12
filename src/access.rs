use crate::session;
use anyhow::{Result, bail, ensure};
use std::{
    env,
    io::{self, Seek},
    net::{Shutdown, TcpListener},
    os::unix::process::CommandExt,
    process::{Command, Stdio},
    sync::Arc,
};

const WRITE: &str = r#"
tmp=$(mktemp -- "$1.XXXXXXXX")
trap 'rm -f -- "$tmp"' EXIT
cat > "$tmp"
test "$(wc -c < "$tmp")" = "$2" || { echo 'incomplete write' >&2; exit 1; }
if test -f "$1" && ! test -L "$1"; then chmod --reference="$1" -- "$tmp"; fi
mv -fT -- "$tmp" "$1"
"#;

fn relay(reader: &mut dyn io::Read, writer: &mut dyn io::Write) {
    let _ = io::copy(reader, writer);
}

pub fn client(args: &[String]) -> Result<()> {
    match args {
        [cmd, name, path] if cmd == "read" || cmd == "write" => {
            ensure!(!path.is_empty(), "expected a file path");
            let mut run = Command::new(env::current_exe()?);
            run.args(["exec", name, "--"]);
            if cmd == "read" {
                run.stdin(Stdio::null()).args([
                    "cat",
                    "--",
                    if path == "-" { "./-" } else { path },
                ]);
            } else {
                let mut file = tempfile::tempfile()?;
                let size = io::copy(&mut io::stdin().lock(), &mut file)?;
                file.rewind()?;
                run.args(["sh", "-ec", WRITE, "write", path, &size.to_string()])
                    .stdin(file);
            }
            Err(run.exec().into())
        }
        [cmd, name, port] if cmd == "preview" => {
            ensure!(port.parse::<u16>()? > 0, "expected port 1..65535");
            let exe = env::current_exe()?;
            let mut target = Command::new(&exe);
            target.env_remove("ORTAM_PREVIEW_PATH");
            let result = target.args(["__target", name]).output()?;
            ensure!(
                result.status.success(),
                "{}",
                String::from_utf8_lossy(&result.stderr).trim()
            );
            let id = String::from_utf8(result.stdout)?;
            ensure!(id.starts_with(".vm-"), "invalid preview target");
            let listener = TcpListener::bind(("127.0.0.1", 0))?;
            println!(
                "http://{}{}",
                listener.local_addr()?,
                env::var("ORTAM_PREVIEW_PATH").unwrap_or_default()
            );
            let slots = Arc::new(());
            for stream in listener.incoming() {
                let socket = stream?;
                if Arc::strong_count(&slots) > 32 {
                    continue;
                }
                let slot = slots.clone();
                let mut child = Command::new(&exe)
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
        [cmd, ..] if matches!(cmd.as_str(), "read" | "write" | "preview") => {
            bail!("{}", session::HELP)
        }
        _ => Ok(()),
    }
}
