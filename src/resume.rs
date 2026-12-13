use super::*;
use serde_json::{Value, json};
use std::io::{BufRead, BufReader};
use std::os::unix::net::UnixStream;

#[derive(Debug)]
pub struct StillPaused;

impl std::fmt::Display for StillPaused {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("QEMU refused to resume and is still paused")
    }
}

struct Monitor(BufReader<UnixStream>);
impl Monitor {
    fn open(dir: &Path) -> Result<Self> {
        let start = Instant::now();
        let s = loop {
            match UnixStream::connect(dir.join("qmp")) {
                Ok(s) => break s,
                Err(_) if start.elapsed() < Duration::from_secs(3) => {
                    sleep(Duration::from_millis(5))
                }
                Err(e) => return Err(e.into()),
            }
        };
        s.set_read_timeout(Some(Duration::from_secs(180)))?;
        let mut m = Self(BufReader::new(s));
        m.call("qmp_capabilities", json!({}))?;
        Ok(m)
    }
    fn share_memory(&mut self) -> Result<()> {
        self.call(
            "migrate-set-capabilities",
            json!({"capabilities":[{"capability":"x-ignore-shared","state":true}]}),
        )?;
        Ok(())
    }
    fn call(&mut self, cmd: &str, args: Value) -> Result<Value> {
        writeln!(
            self.0.get_mut(),
            "{}",
            json!({"execute":cmd,"arguments":args})
        )?;
        loop {
            let mut line = String::new();
            ensure!(
                self.0.read_line(&mut line)? != 0,
                "QEMU closed monitor during {cmd}"
            );
            let mut v: Value = serde_json::from_str(&line)?;
            if let Some(err) = v.get("error") {
                let rejected = anyhow::anyhow!("{cmd}: {err}");
                if cmd == "cont" && self.require_paused().is_ok() {
                    return Err(rejected.context(StillPaused));
                }
                return Err(rejected);
            }
            if let Some(r) = v.get_mut("return") {
                return Ok(r.take());
            }
        }
    }
    fn require_paused(&mut self) -> Result<()> {
        let state = self.call("query-status", json!({}))?;
        ensure!(
            state["status"] == "paused",
            "expected paused VM, got {state}"
        );
        Ok(())
    }
    fn migrate(&mut self, cmd: &str) -> Result<()> {
        self.call(cmd, json!({"uri":"file:devices"}))?;
        let start = Instant::now();
        loop {
            let v = self.call("query-migrate", json!({}))?;
            match v["status"].as_str() {
                Some("completed") => return Ok(()),
                Some("failed" | "cancelled") => bail!("migration failed: {v}"),
                _ => ensure!(
                    start.elapsed() < Duration::from_secs(30),
                    "migration timeout: {v}"
                ),
            }
            sleep(Duration::from_millis(5));
        }
    }
}
pub enum Source {
    Boot,
    Branch,
    Wake,
}
pub fn start(dir: &Path, source: Source, claim: impl FnOnce() -> Result<()>) -> Result<()> {
    let mut m = Monitor::open(dir)?;
    if matches!(source, Source::Boot) {
        let state = m.call("query-status", json!({}))?;
        ensure!(
            state["status"] == "prelaunch",
            "expected fresh VM, got {state}"
        );
    } else {
        m.share_memory()?;
        m.migrate("migrate-incoming")?;
        m.require_paused()?;
    }
    claim().context("cannot claim computer")?;
    m.call("cont", json!({})).context("starting execution")?;
    Ok(())
}
pub fn freeze<T>(dir: &Path, restart: bool, capture: impl FnOnce() -> Result<T>) -> Result<T> {
    let mut m = Monitor::open(dir)?;
    m.share_memory()?;
    let result = m
        .call("stop", json!({}))
        .and_then(|_| m.require_paused())
        .and_then(|_| m.migrate("migrate"))
        .and_then(|_| capture())
        .and_then(|frozen| {
            if restart {
                m.call("cont", json!({}))?;
            }
            Ok(frozen)
        });
    if result.is_err() {
        drop(m);
        recover(dir)?;
    }
    result
}

pub fn recover(dir: &Path) -> Result<()> {
    let mut m = Monitor::open(dir).context("could not reconnect to paused guest")?;
    if m.call("query-status", json!({}))?["running"] == true {
        return Ok(());
    }
    let _ = m.call("migrate_cancel", json!({}));
    let started = Instant::now();
    loop {
        let status = m.call("query-migrate", json!({}))?;
        if matches!(
            status["status"].as_str(),
            None | Some("none" | "failed" | "cancelled" | "completed")
        ) {
            break;
        }
        ensure!(
            started.elapsed() < Duration::from_secs(180),
            "could not cancel migration: {status}"
        );
        sleep(Duration::from_millis(50));
    }
    let state = m.call("query-status", json!({}))?;
    match state["status"].as_str() {
        Some("running") => return Ok(()),
        Some("paused" | "postmigrate") => m.call("cont", json!({}))?,
        _ => bail!("cannot resume VM in state {state}"),
    };
    ensure!(
        m.call("query-status", json!({}))?["running"] == true,
        "guest remained paused"
    );
    Ok(())
}

#[test]
fn failed_vm_cannot_publish_or_consume_a_checkpoint() -> Result<()> {
    for state in ["internal-error", "shutdown"] {
        for incoming in [false, true] {
            let home = tempfile::tempdir()?;
            let dir = home.path();
            let listener = std::os::unix::net::UnixListener::bind(dir.join("qmp"))?;
            let server = std::thread::spawn(move || {
                loop {
                    let (stream, _) = listener.accept().unwrap();
                    let mut lines = BufReader::new(&stream).lines().peekable();
                    if lines.peek().is_none() {
                        break;
                    }
                    for line in lines {
                        let cmd: Value = serde_json::from_str(&line.unwrap()).unwrap();
                        let reply = match cmd["execute"].as_str().unwrap() {
                            "query-status" => json!({"status":state,"running":false}),
                            "query-migrate" => json!({"status":"completed"}),
                            "cont" | "migrate" => panic!("unexpected command {cmd}"),
                            _ => json!({}),
                        };
                        writeln!(&stream, "{}", json!({"return":reply})).unwrap();
                    }
                }
            });
            let saved = dir.join("saved");
            let err = if incoming {
                fs::create_dir(&saved)?;
                start(dir, Source::Wake, || {
                    fs::remove_dir(&saved).map_err(Into::into)
                })
                .unwrap_err()
            } else {
                freeze::<()>(dir, true, || panic!("published failed VM")).unwrap_err()
            };
            drop(UnixStream::connect(dir.join("qmp"))?);
            server.join().unwrap();
            assert!(err.to_string().contains(state), "{err}");
            assert_eq!(saved.exists(), incoming);
        }
    }
    Ok(())
}

#[test]
fn only_an_explicit_refusal_while_paused_permits_retry() -> Result<()> {
    for (reply, retry) in [
        ("", false),
        (r#"{"error":{}}"#, false),
        (
            r#"{"error":{}}
{"return":{"status":"running"}}"#,
            false,
        ),
        (
            r#"{"error":{}}
{"return":{"status":"paused"}}"#,
            true,
        ),
    ] {
        let (client, mut server) = UnixStream::pair()?;
        if !reply.is_empty() {
            writeln!(server, "{reply}")?;
        }
        server.shutdown(std::net::Shutdown::Write)?;
        let error = Monitor(BufReader::new(client))
            .call("cont", json!({}))
            .unwrap_err();
        assert_eq!(error.is::<StillPaused>(), retry, "{error:#}");
    }
    Ok(())
}
