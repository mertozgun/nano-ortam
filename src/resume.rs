use super::*;
use serde_json::{Value, json};
use std::io::{BufRead, BufReader};
use std::os::unix::net::UnixStream;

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
                bail!("{cmd}: {err}")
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
pub enum Source<'a> {
    Branch,
    Local(std::path::PathBuf, fs::File),
    Shared(&'a crate::store::Store, &'a str),
}
pub fn restore(dir: &Path, source: Source<'_>) -> Result<()> {
    let mut m = Monitor::open(dir)?;
    m.share_memory()?;
    m.migrate("migrate-incoming")?;
    m.require_paused()?;
    let branch = matches!(source, Source::Branch);
    match source {
        Source::Branch => {}
        Source::Shared(store, name) => store
            .put(&format!("claims/{name}"), crate::disk::id().as_bytes())
            .context("cannot claim snapshot, already resumed or storage unavailable")?,
        Source::Local(source, _lock) => {
            fs::rename(source, dir.join("consumed"))?;
            fs::File::open(dir.parent().context("missing home")?)?.sync_all()?;
        }
    }
    m.call("cont", json!({})).context(if branch {
        "branch execution unconfirmed"
    } else {
        "snapshot consumed, execution unconfirmed"
    })?;
    let _ = fs::remove_dir_all(dir.join("consumed"));
    Ok(())
}
pub fn freeze(dir: &Path, restart: bool, save: impl FnOnce() -> Result<usize>) -> Result<usize> {
    let mut m = Monitor::open(dir)?;
    m.share_memory()?;
    let result = m
        .call("stop", json!({}))
        .and_then(|_| m.require_paused())
        .and_then(|_| m.migrate("migrate"))
        .and_then(|_| save())
        .and_then(|n| {
            if restart {
                m.call("cont", json!({}))?;
            }
            Ok(n)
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
                restore(dir, Source::Local(saved.clone(), fs::File::open(&saved)?)).unwrap_err()
            } else {
                freeze(dir, true, || panic!("published failed VM")).unwrap_err()
            };
            drop(UnixStream::connect(dir.join("qmp"))?);
            server.join().unwrap();
            assert!(err.to_string().contains(state), "{err}");
            assert_eq!(saved.exists(), incoming);
        }
    }
    Ok(())
}
