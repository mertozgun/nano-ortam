use super::*;
use crate::{
    disk::{self, Backend, Config, Disk, Phase, Publication},
    store::Store,
};
use rayon::prelude::*;
use rustix::event::{PollFd, PollFlags, Timespec, poll};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::{
    io::{BufRead, BufReader, Read},
    os::unix::{
        fs::DirBuilderExt,
        net::{UnixListener, UnixStream},
        process::CommandExt,
    },
    path::PathBuf,
    sync::{Arc, Mutex},
};
pub const HELP: &str = "ortam connect [SSH_ALIAS] | disconnect
ortam up NAME [--new] [--memory MiB] [--cpus N] [--internet | --offline] [--json]
ortam exec NAME [--tty] -- COMMAND ... | exec NAME
ortam read NAME PATH | write NAME PATH < FILE
ortam preview NAME PORT | desktop NAME watch|control
ortam ps | inspect NAME [--live] | delete NAME[@ID] ...
ortam save NAME[@ID] COPY [--json] | stop NAME
ortam save NAME@ID COPY --request KEY [--json]
ortam suspend NAME
ortam fork NAME [--internet | --offline] CHILD ... [--json]
ortam run NAME [--discard] [--internet | --offline] -- COMMAND ...
ortam ls | api OPERATION < request.json

Run ortam server --help on the host for setup and maintenance.";

pub const SERVER: &str = "ortam server install s3://BUCKET/PREFIX
ortam server status
ortam server recover NAME TOKEN
ortam server import NAME IMAGE.qcow2
ortam server pack NEW_DIRECTORY
ortam server serve TOKEN_FILE [PORT]";

#[derive(Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub enum Status {
    #[default]
    Starting,
    Login,
    Checking {
        clock: bool,
        dns: bool,
    },
    Running,
    Stopping,
    Unsaved,
}

impl std::fmt::Display for Status {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Starting => "starting",
            Self::Login | Self::Checking { .. } => "unconfirmed",
            Self::Running => "running",
            Self::Stopping => "stopping",
            Self::Unsaved => "unsaved",
        })
    }
}

#[derive(Default, Serialize, Deserialize)]
pub struct Live {
    pub session: String,
    id: String,
    pub config: Config,
    pub port: String,
    pub dir: PathBuf,
    store: String,
    pub state: Status,
}

pub(crate) fn home() -> Result<PathBuf> {
    let home = match env::var_os("ORTAM_HOME") {
        Some(h) => PathBuf::from(h),
        None => PathBuf::from(env::var_os("HOME").context("set HOME or ORTAM_HOME")?)
            .join(".nano-ortam"),
    };
    fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(&home)?;
    ensure!(
        fs::metadata(&home)?.permissions().mode() & 0o077 == 0,
        "ORTAM_HOME must be private (mode 700)"
    );
    Ok(fs::canonicalize(home)?)
}
pub(crate) fn valid(name: &str) -> Result<()> {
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

pub(crate) fn target(arg: &str) -> Result<(&str, Option<&str>)> {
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

pub(crate) fn lock(home: &Path, name: &str) -> Result<fs::File> {
    valid(name)?;
    Ok(fs::File::options()
        .create(true)
        .read(true)
        .append(true)
        .open(home.join(format!("{name}.lock")))?)
}
fn runner_holds(file: &fs::File) -> Result<bool> {
    match file.try_lock_shared() {
        Err(fs::TryLockError::WouldBlock) => Ok(true),
        Ok(()) => Ok(false),
        Err(e) => Err(e.into()),
    }
}
fn current(home: &Path, name: &str) -> Result<Live> {
    local(home, name)?.with_context(|| format!("{name} is not running"))
}
fn local(home: &Path, key: &str) -> Result<Option<Live>> {
    let (name, expected) = target(key)?;
    if !runner_holds(&lock(home, name)?)? {
        return Ok(None);
    }
    let registry =
        fs::File::open(home.join(format!("{name}.live"))).context("runner is starting")?;
    let mut vm: Live = serde_json::from_reader(BufReader::new(&registry))?;
    if vm.state == Status::Running && !runner_holds(&registry)? {
        vm.state = Status::Login;
    }
    ensure!(
        vm.store == Store::open(home, false)?.identity()?,
        "runner is using a different store"
    );
    ensure!(
        expected.is_none_or(|id| id == vm.id),
        "{name} has been replaced"
    );
    Ok(Some(vm))
}
fn start(home: &Path, key: &str, args: &[String]) -> Result<String> {
    let (name, expected) = target(key)?;
    let boot = fs::File::options()
        .create(true)
        .append(true)
        .open(home.join(format!("{name}.boot")))?;
    boot.lock()?;
    if let Some(vm) = local(home, key)? {
        ensure!(
            !args.iter().any(|arg| arg == "--new"),
            "computer already exists, choose a new name"
        );
        ensure!(vm.state == Status::Running, "{name} is {}", vm.state);
        ensure!(
            configure(vm.config, args)? == vm.config,
            "stop {name} before changing its configuration"
        );
        drop(boot);
        ensure!(
            probe_login(&vm.dir, &vm.port, "true")?,
            "{name} login unconfirmed"
        );
        return Ok(vm.id);
    }
    let log = home.join(format!("{name}.log"));
    let mut runner = Command::new(env::current_exe()?);
    if env::var("ORTAM_STORE").is_ok_and(|s| s.starts_with("s3://"))
        && env::var_os("RAYON_NUM_THREADS").is_none()
    {
        runner.env("RAYON_NUM_THREADS", "16");
    }
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    if env::var_os("MALLOC_MMAP_THRESHOLD_").is_none() {
        runner.env("MALLOC_MMAP_THRESHOLD_", "131072");
    }
    let mut child = runner
        .args(["__run", key])
        .args(args)
        .process_group(0)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(fs::File::options().create(true).append(true).open(&log)?)
        .spawn()?;
    let mut msg = String::new();
    BufReader::new(child.stdout.take().unwrap()).read_line(&mut msg)?;
    if msg.is_empty() {
        let _ = child.wait();
        let log_text = fs::read_to_string(&log).unwrap_or_default();
        bail!(
            "start failed ({}): {}",
            log.display(),
            log_text
                .rsplit_once("Error: ")
                .map_or(log_text.trim(), |(_, cause)| cause.trim())
        )
    }
    let (id, message): (Option<String>, String) = serde_json::from_str(&msg)?;
    let id = id.with_context(|| message.clone())?;
    ensure!(
        expected.is_none_or(|pin| pin == id),
        "{name} has been replaced"
    );
    let _ = writeln!(std::io::stderr(), "{message}");
    Ok(id)
}

impl Live {
    fn new(config: Config) -> Self {
        Self {
            session: disk::id(),
            config,
            ..Self::default()
        }
    }
}
fn workspace(home: &Path) -> Result<(Option<tempfile::TempDir>, tempfile::TempDir)> {
    let mut builder = tempfile::Builder::new();
    builder.permissions(fs::Permissions::from_mode(0o700));
    let alias = (home.as_os_str().len() > 78)
        .then(|| builder.tempdir_in("/tmp"))
        .transpose()?;
    let root = match &alias {
        Some(dir) => {
            let link = dir.path().join("home");
            std::os::unix::fs::symlink(home, &link)?;
            link
        }
        None => home.to_owned(),
    };
    Ok((alias, builder.prefix(".vm-").tempdir_in(root)?))
}
fn serve_disk(dir: &Path, disk: &Disk) -> Result<std::thread::JoinHandle<Result<()>>> {
    let socket = UnixListener::bind(dir.join("disk.sock"))?;
    let device = disk.clone();
    Ok(std::thread::spawn(move || nbd::serve(socket, device)))
}
fn guest_command(dir: &Path, port: &str, args: &[String], tty: bool) -> Command {
    let mut c = guest_ssh(dir, port, if tty { &["-t"] } else { &["-T"] });
    c.arg(fleet::shell_words(args));
    c
}
fn run_once(name: &str, discard: bool, args: &[String], network: Option<bool>) -> Result<ExitCode> {
    let home = home()?;
    let (_alias, tmp) = workspace(&home)?;
    let dir = tmp.path();
    let backend = Backend::new(&home, false)?;
    let (mut disk, head) = Disk::open(backend, name, dir)?;
    let io = serve_disk(dir, &disk)?;
    let mut live = Live::new(head.config);
    live.config.internet = network.unwrap_or(live.config.internet);
    seed(dir, &live.session)?;

    let mut vm = launch(dir, &mut live, None, || Ok(()))?;
    disk.check()?;
    disk.ready();
    if live.state != Status::Running {
        let _ = writeln!(std::io::stderr(), "Guest DNS route unconfirmed");
    }
    let mut child = ChildGuard(guest_command(dir, &live.port, args, false).spawn()?);
    loop {
        disk.check()?;
        if let Some(status) = child.0.try_wait()? {
            disk.check()?;
            if status.success() && !discard {
                sync_guest(dir, &live, Some(&mut vm))?;
                io.join()
                    .map_err(|_| anyhow::anyhow!("disk worker failed"))??;
                disk.commit(head)?;
                let _ = writeln!(std::io::stderr(), "Committed {name}");
            }
            return Ok(ExitCode::from(status.code().unwrap_or(255) as u8));
        }
        sleep(Duration::from_millis(10));
    }
}

#[cfg(target_os = "linux")]
fn volatile_ram(dir: &Path) -> Result<fs::File> {
    use std::os::{fd::AsRawFd, unix::fs::symlink};
    let ram = disk::ram()?;
    symlink(
        format!("/proc/{}/fd/{}", std::process::id(), ram.as_raw_fd()),
        dir.join("memory"),
    )?;
    Ok(ram)
}

#[derive(Debug, Serialize, Deserialize)]
enum Control {
    Delete,
    Save(String),
    SaveJson(String),
    Fork,
    Suspend,
    Stop,
}

fn request(vm: &Live, action: Control) -> Result<String> {
    let socket = UnixStream::connect(vm.dir.join("control"))?;
    serde_json::to_writer(&socket, &action)?;
    socket.shutdown(std::net::Shutdown::Write)?;
    let result: Result<String, String> = serde_json::from_reader(BufReader::new(socket))
        .with_context(|| format!("{action:?} unconfirmed"))?;
    let msg = result.map_err(anyhow::Error::msg)?;
    if !matches!(action, Control::Fork | Control::SaveJson(_)) {
        let _ = writeln!(std::io::stderr(), "{msg}");
    }
    Ok(msg)
}

fn policy(args: &[String]) -> (&[String], Option<bool>) {
    match args {
        [flag, rest @ ..] if matches!(flag.as_str(), "--internet" | "--offline") => {
            (rest, Some(flag == "--internet"))
        }
        _ => (args, None),
    }
}
fn branches<'a>(name: &str, children: &'a [String]) -> Result<(&'a [String], Option<bool>)> {
    let (name, _) = target(name)?;
    let (children, network) = policy(children);
    ensure!(!children.is_empty(), "{HELP}");
    for (i, child) in children.iter().enumerate() {
        valid(child)?;
        ensure!(
            child != name && !children[..i].contains(child),
            "expected distinct child names"
        );
    }
    Ok((children, network))
}

fn capture(home: &Path, name: &str) -> Result<String> {
    request(&current(home, name)?, Control::Fork)
}

fn fork(home: &Path, name: &str, args: &[String], pool: &[&str]) -> Result<()> {
    let (args, json) = json_output(args);
    let (children, network) = branches(name, args)?;
    let backend = Backend::new(home, false)?;
    let checks = children
        .par_iter()
        .map(|name| disk::Entry::vacant(&backend.store, name))
        .collect::<Vec<_>>();
    if json && checks.iter().any(Result::is_err) {
        for (name, check) in children.iter().zip(&checks) {
            let error = match check {
                Err(e) => format!("{e:#}"),
                Ok(_) => "skipped because another child name is unavailable".into(),
            };
            writeln!(
                std::io::stdout(),
                "{}",
                json!({"name": name, "error": error})
            )?;
        }
    }
    let targets = checks.into_iter().collect::<Result<Vec<_>>>()?;
    let parent = disk::Entry::read(&backend.store, name)?;
    let realm = backend.store.identity()?;
    let (manifest, mut config, mut phase, _): disk::Record =
        if matches!(parent.head().phase, Phase::Running { .. }) {
            let key = format!("{}@{}", target(name)?.0, parent.head().id);
            let reply = if pool.is_empty() {
                capture(home, &key)?
            } else {
                let runner = fleet::owner(pool, parent.head())?;
                fleet::query(runner, &realm, &["__capture".into(), key])?
            };
            let record: disk::Record = serde_json::from_str(&reply)?;
            ensure!(record.3 == parent.head().id, "parent has been replaced");
            record
        } else {
            parent.snapshot()?
        };
    if let Some(internet) = network {
        config.internet = internet;
    }
    if let Phase::Suspended(ref mut image) = phase {
        image.session = None;
    }
    let places = fleet::place(pool, &realm, &phase, children.len(), config.memory)?;
    let failures = children
        .par_iter()
        .zip(targets)
        .enumerate()
        .map(|(i, (name, mut child))| -> Result<usize> {
            child.config = config;
            child.phase = phase.clone();
            let mut record = json!({"name":name, "id":child.id});
            let launch = child.publish(&backend, &manifest).and_then(|_| {
                let key = format!("{name}@{}", child.id);
                if let Some(host) = places.get(i) {
                    if !json {
                        return fleet::apply(host, &realm, &["up".into(), key]);
                    }
                    let reply = fleet::query(host, &realm, &["up".into(), key, "--json".into()])
                        .context("startup unconfirmed")?;
                    ensure!(
                        serde_json::from_str::<serde_json::Value>(&reply)? == record,
                        "runner did not confirm {name}@{}",
                        child.id
                    );
                } else {
                    start(home, &key, &[])?;
                }
                Ok(())
            });
            if let Err(e) = &launch {
                if json {
                    record["error"] = format!("{e:#}").into();
                } else {
                    eprintln!("{name}@{}: {e:#}", child.id);
                }
            }
            if json {
                writeln!(std::io::stdout(), "{record}")?;
            }
            Ok(usize::from(launch.is_err()))
        })
        .sum::<Result<usize>>()?;
    ensure!(
        failures == 0,
        "{failures} forks unconfirmed. Inspect each child. Use up for a stopped or suspended child. For a claim, check the runner and use ortam server recover only after fencing it"
    );
    Ok(())
}

fn configure(mut config: Config, args: &[String]) -> Result<Config> {
    let mut network = None;
    let mut opts = args.iter();
    while let Some(opt) = opts.next() {
        match opt.as_str() {
            "--memory" => {
                config.memory = opts.next().context("expected MiB")?.parse()?;
            }
            "--cpus" => {
                config.cpus = opts.next().context("expected CPU count")?.parse()?;
            }
            "--internet" | "--offline" => {
                ensure!(network.is_none(), "choose one network policy");
                network = Some(opt == "--internet");
            }
            _ => bail!("unknown option {opt}"),
        }
    }
    if let Some(value) = network {
        config.internet = value;
    }
    ensure!(
        (512..=65536).contains(&config.memory)
            && config.memory.is_multiple_of(2)
            && (1..=64).contains(&config.cpus),
        "expected even memory in MiB (512..65536) and 1..64 CPUs"
    );
    Ok(config)
}

fn rejoin<T>(live: &mut Live, captured: Result<T>) -> Result<T> {
    if matches!(sync_clock(&live.dir, live), Ok(true)) {
        if let Status::Checking { dns, .. } = live.state {
            live.state = if dns {
                Status::Checking { clock: false, dns }
            } else {
                Status::Running
            };
        }
        return captured;
    }
    live.state = Status::Login;
    captured.context("guest login and clock sync unconfirmed")?;
    bail!("guest login unconfirmed, check ortam ps")
}

fn serve(home: &Path, key: &str, args: &[String]) -> Result<()> {
    let (name, _) = target(key)?;
    let started = Instant::now();
    let guard = lock(home, name)?;
    guard.try_lock().context("name already in use")?;
    let registry = home.join(format!("{name}.live"));
    if registry.try_exists()? {
        fs::remove_file(&registry)?;
    }
    let backend = Backend::new(home, false)?;
    let entry = disk::Entry::read(&backend.store, key)?;
    let args = match args {
        [flag, rest @ ..] if flag == "--new" => {
            valid(key)?;
            ensure!(
                entry.state().is_none(),
                "computer already exists, choose a new name"
            );
            rest
        }
        _ => args,
    };
    let runner = env::var("ORTAM_RUNNER")
        .ok()
        .or_else(|| entry.head().runner().map(str::to_owned));
    let (_alias, tmp) = workspace(home)?;
    let dir = tmp.path();
    let pending = entry
        .head()
        .claim()
        .map(|id| home.join(format!("pending/{id}")));
    let (mut head, mut disk, phase) = entry.attach(&backend, home, dir)?;
    let config = configure(head.config, args)?;
    let mut live = Live::new(config);
    live.id = head.id.clone();
    let (image, source) = if let Phase::Suspended(saved) = phase {
        ensure!(
            config.memory == head.config.memory && config.cpus == head.config.cpus,
            "stop the computer before resizing"
        );
        let source = if let Some(id) = &saved.session {
            live.session.clone_from(id);
            resume::Source::Wake
        } else {
            resume::Source::Branch
        };
        (Some(saved), source)
    } else {
        seed(dir, &live.session)?;
        (None, resume::Source::Boot)
    };
    let original = std::mem::replace(&mut head.config, config);
    let head = Arc::new(Mutex::new(head));
    disk.live = Some(head.clone());
    live.dir = dir.into();
    live.store = backend.store.identity()?;
    let mut published = None;
    let record = |live: &Live, published: &mut Option<(Status, fs::File)>| -> Result<()> {
        if matches!(published, Some((state, _)) if *state == live.state) {
            return Ok(());
        }
        *published = None;
        let mut temp = tempfile::NamedTempFile::new_in(home)?;
        temp.as_file().try_lock()?;
        serde_json::to_writer(temp.as_file_mut(), live)?;
        *published = Some((live.state, temp.persist(&registry)?));
        Ok(())
    };
    record(&live, &mut published)?;
    ensure!(
        env::var_os("AWS_SESSION_TOKEN").is_none() || !backend.store.remote(),
        "live sessions require long-lived S3 credentials"
    );
    let ram = backend.for_memory();
    #[cfg(target_os = "linux")]
    let mut backing = Some(volatile_ram(dir)?);
    if let Some(saved) = &image {
        saved.stage(&ram, dir, live.config.memory)?;
    }
    let io = serve_disk(dir, &disk)?;
    let listener = UnixListener::bind(dir.join("control"))?;
    listener.set_nonblocking(true)?;
    let machine = portable::machine()?;
    let claim = || -> Result<()> {
        let mut h = head.lock().unwrap();
        h.phase = Phase::Running {
            token: disk::id(),
            runner,
        };
        h.advance(&disk)?;
        if let Some(record) = pending {
            let _ = fs::remove_file(record);
        }
        Ok(())
    };
    let mut vm = match launch(dir, &mut live, Some(source), claim) {
        Ok(vm) => vm,
        Err(error) => {
            if error.is::<resume::StillPaused>()
                && let Some(saved) = image
            {
                let mut h = head.lock().unwrap();
                h.config = original;
                if let Publication::Unconfirmed(failed) = h.suspend(&disk, home, *saved, false)? {
                    return Err(failed.context("wake refused, suspension unconfirmed"));
                }
                return Err(error.context("wake refused, suspension retained"));
            }
            return Err(error.context(format!("starting {name}")));
        }
    };
    let mut previous = image.map(|saved| saved.memory);

    disk.check()?;
    disk.ready();
    let (ready, status) = if let Err(error) = record(&live, &mut published) {
        let _ = writeln!(std::io::stderr(), "publishing runner status: {error:#}");
        (
            None,
            "Guest active, runner status unconfirmed. Check ps for",
        )
    } else if live.state == Status::Running {
        (Some(&live.id), "Ready")
    } else {
        (
            None,
            "Guest active, login, clock or DNS unconfirmed. Try exec on",
        )
    };
    let message = format!(
        "{status} {name} in {:.2}s, {} compressed block bytes fetched{}",
        started.elapsed().as_secs_f64(),
        backend.bytes(),
        if previous.is_some() {
            format!(", {} compressed RAM bytes fetched", ram.bytes())
        } else {
            String::new()
        }
    );
    let _ = writeln!(std::io::stdout(), "{}", json!([ready, message]));
    let mut io = Some(io);
    let mut login = Instant::now();

    loop {
        let status = vm.0.try_wait()?;
        let exited = live.state != Status::Unsaved && status.is_some();
        let healthy = disk.check().and_then(|_| {
            ensure!(status.is_none_or(|s| s.success()), "VM failed");
            if io.as_ref().is_some_and(|thread| thread.is_finished()) {
                io.take()
                    .unwrap()
                    .join()
                    .map_err(|_| anyhow::anyhow!("disk worker failed"))??;
            }
            Ok(())
        });
        if let Err(e) = healthy {
            let _ = fs::remove_file(registry);
            bail!("session failed: {e:#}. Check the last confirmed disk flush before recovery")
        }
        if exited {
            live.state = Status::Unsaved;
        }
        if login.elapsed() >= Duration::from_secs(5) {
            if live.state == Status::Login {
                if matches!(
                    probe_login(dir, &live.port, "test -e /run/ortam-ready"),
                    Ok(true)
                ) {
                    live.state = Status::Checking {
                        clock: true,
                        dns: true,
                    };
                } else if let Err(err) = resume::recover(dir) {
                    let _ = writeln!(
                        std::io::stderr(),
                        "checking guest after failed login: {err:#}"
                    );
                }
            }
            confirm(dir, &mut live);
            login = Instant::now();
        }
        let _ = record(&live, &mut published);
        let mut client = if exited {
            None
        } else {
            match listener.accept() {
                Ok((s, _)) => Some(s),
                Err(e) => {
                    if e.kind() != std::io::ErrorKind::WouldBlock {
                        let _ = writeln!(std::io::stderr(), "control: {e}");
                        sleep(Duration::from_millis(25));
                    }
                    None
                }
            }
        };
        let action = if let Some(s) = client.as_mut() {
            let mut input = Vec::new();
            if s.set_nonblocking(false).is_err()
                || s.set_read_timeout(Some(Duration::from_secs(3))).is_err()
                || s.take(257).read_to_end(&mut input).is_err()
            {
                continue;
            }
            if input.len() > 256 {
                let _ = std::io::copy(s, &mut std::io::sink());
                continue;
            }
            let Ok(action) = serde_json::from_slice(&input) else {
                continue;
            };
            action
        } else if exited {
            Control::Stop
        } else {
            let mut control = [PollFd::new(&listener, PollFlags::IN)];
            let timeout = Timespec {
                tv_sec: 0,
                tv_nsec: 250_000_000,
            };
            if let Err(e) = poll(&mut control, Some(&timeout))
                && e != rustix::io::Errno::INTR
            {
                sleep(Duration::from_millis(25));
            }
            continue;
        };
        let mut release = false;
        let result = (|| -> Result<String> {
            disk.check()?;
            if matches!(live.state, Status::Stopping | Status::Unsaved)
                && !matches!(action, Control::Stop | Control::Delete)
            {
                bail!("shutdown incomplete, retry stop")
            }
            if !matches!(action, Control::Save(_) | Control::SaveJson(_)) {
                published = None;
            }
            match &action {
                Control::Delete => {
                    if live.state != Status::Unsaved {
                        vm.0.kill()?;
                        vm.0.wait()?;
                    }
                    release = true;
                    let mut h = head.lock().unwrap();
                    h.phase = Phase::Stopped;
                    h.tombstone(&backend.store)
                        .with_context(|| format!("guest gone, deletion of {name}@{} unconfirmed, check inspect for a remaining claim", live.id))?;
                    Ok(format!("Deleted {name}"))
                }
                Control::Save(save) | Control::SaveJson(save) => {
                    let child = disk::Entry::vacant(&backend.store, save)?;
                    sync_guest(dir, &live, None)?;
                    let (n, id) = disk.save_copy(child, dir)?;
                    if matches!(action, Control::SaveJson(_)) {
                        Ok(id)
                    } else {
                        Ok(format!("Saved {save} ({n} changed blocks)"))
                    }
                }
                Control::Fork => {
                    ensure!(live.state == Status::Running, "{name} is {}", live.state);
                    let capture = resume::freeze(dir, true, || {
                        Ok((portable::Image::capture(dir, true)?, disk.frozen(dir)?))
                    });
                    let (frame, branch) = rejoin(&mut live, capture)?;
                    let _ = record(&live, &mut published);
                    let image =
                        portable::Image::prepare(&ram, dir, &live, frame, &machine, &mut previous)?;
                    Ok(serde_json::to_string(&(
                        branch.store(&backend)?,
                        config,
                        Phase::Suspended(Box::new(image)),
                        &live.id,
                    ))?)
                }
                Control::Suspend => {
                    sync_guest(dir, &live, None)?;
                    let publication = resume::freeze(dir, false, || {
                        let frame = portable::Image::capture(dir, false)?;
                        let image = portable::Image::prepare(
                            &ram,
                            dir,
                            &live,
                            frame,
                            &machine,
                            &mut previous,
                        )?;
                        let mut h = head.lock().unwrap();
                        disk.stage()?;
                        let publication = h.suspend(&disk, home, image, true)?;
                        h.phase = Phase::Stopped;
                        Ok(publication)
                    });
                    let publication = match publication {
                        Ok(saved) => saved,
                        Err(error) => return rejoin(&mut live, Err(error)),
                    };
                    release = true;
                    if let Publication::Unconfirmed(error) = publication {
                        return Err(error.context("suspension unconfirmed"));
                    }
                    Ok(format!("Suspended {name}"))
                }
                Control::Stop => {
                    if live.state != Status::Unsaved {
                        if live.state == Status::Login {
                            resume::recover(dir)?;
                        }
                        live.state = Status::Stopping;
                        sync_guest(dir, &live, Some(&mut vm))?;
                        live.state = Status::Unsaved;
                        let _ = record(&live, &mut published);
                    }
                    ensure!(vm.0.wait()?.success(), "guest failed");
                    #[cfg(target_os = "linux")]
                    backing.take();
                    let _ = fs::remove_file(dir.join("memory"));
                    if let Some(thread) = io.take() {
                        thread
                            .join()
                            .map_err(|_| anyhow::anyhow!("disk worker failed"))??;
                    }
                    let mut owner = head.lock().unwrap();
                    owner.phase = Phase::Stopped;
                    let (n, target, publication) =
                        owner.checkpoint(&mut disk).with_context(|| {
                            format!("guest stopped, restore storage and retry ortam stop {name}")
                        })?;
                    release = true;
                    if let Publication::Unconfirmed(error) = publication {
                        return Err(error.context(format!(
                            "saved as {target}, latest revision of {name} unconfirmed"
                        )));
                    }
                    Ok(format!("Committed {name} ({n} touched blocks)"))
                }
            }
        })();
        if !release {
            let _ = record(&live, &mut published);
        }
        let response = result.map_err(|e| format!("{e:#}"));
        let reply = || {
            if !matches!(action, Control::Fork) {
                let msg = response.as_ref().unwrap_or_else(|e| e);
                let _ = writeln!(std::io::stderr(), "{msg}");
            }
            if let Some(s) = client {
                let _ = serde_json::to_writer(std::io::BufWriter::new(s), &response);
            }
        };
        if release {
            drop(vm);
            let _ = fs::remove_file(registry);
            drop(tmp);
            drop(guard);
            reply();
            return Ok(());
        }
        reply();
    }
}
pub fn tty(args: &[String]) -> bool {
    matches!(args, [cmd, _, flag, ..] if cmd=="exec" && flag=="--tty")
        && std::io::stdin().is_terminal()
}

fn json_output(args: &[String]) -> (&[String], bool) {
    match args {
        [args @ .., flag] if flag == "--json" => (args, true),
        _ => (args, false),
    }
}

fn live_status(
    home: &Path,
    pool: &[&str],
    store: &Store,
    name: &str,
    head: &disk::Head,
) -> Result<String> {
    let key = format!("{name}@{}", head.id);
    if pool.is_empty() {
        return Ok(current(home, &key)?.state.to_string());
    }
    let runner = fleet::owner(pool, head)?;
    let text = fleet::query(
        runner,
        &store.identity()?,
        &["inspect".into(), key, "--live".into()],
    )?;
    let reply: serde_json::Value = serde_json::from_str(&text)?;
    ensure!(
        reply["name"] == name
            && reply["id"] == head.id
            && reply["recovery"].as_str() == head.claim(),
        "runner claim changed"
    );
    match reply["live"].as_str() {
        Some(status @ ("running" | "starting" | "unconfirmed" | "stopping" | "unsaved")) => {
            Ok(status.into())
        }
        _ => bail!("unconfirmed runner status"),
    }
}

pub fn server(args: &[String]) -> Result<ExitCode> {
    if args.is_empty() || args == ["--help"] || args == ["-h"] {
        println!("{SERVER}");
        return Ok(ExitCode::SUCCESS);
    }
    ensure!(
        env::var_os("ORTAM_CONTROLLER").is_none(),
        "unset ORTAM_CONTROLLER on the server"
    );
    if !fleet::local()? {
        ensure!(
            !fleet::selection()?.try_exists()?,
            "Run server commands on the host. To set up this computer, run ortam disconnect first."
        );
        ensure!(
            matches!(args[0].as_str(), "install" | "import"),
            "Set up this host with ortam server install."
        );
    }
    if matches!(args[0].as_str(), "pack" | "import") {
        ensure!(
            env::var_os("ORTAM_POOL").is_none(),
            "Use a standalone maintenance host."
        );
    }
    match args {
        [cmd, rest @ ..] if cmd == "install" => {
            return Err(Command::new("bash")
                .arg("-c")
                .arg(include_str!("../install.sh"))
                .arg(env::current_exe()?)
                .args(rest)
                .exec()
                .into());
        }
        [cmd, rest @ ..] if cmd == "serve" => return api::serve(rest),
        [cmd] if cmd == "status" => {
            Store::open(&home()?, false)?.confirm_store()?;
            println!("ortam {}   storage reachable", env!("CARGO_PKG_VERSION"));
            return fleet::route(None, &["ps".into()]);
        }
        [cmd] if cmd == "__image" && env::var_os("ORTAM_INSTALLER").is_some() => {
            let store = Store::open(&home()?, true)?;
            store.confirm_store()?;
            ensure!(store.computers()?.is_empty(), "expected an empty store");
            return Err(clean(&mut Command::new("sh"))
                .args(["-c", include_str!("../image.sh")])
                .exec()
                .into());
        }
        [cmd, name, image] if cmd == "import" => {
            valid(name)?;
            let home = home()?;
            let backend = Backend::new(&home, true)?;
            let target = disk::Entry::vacant(&backend.store, name)?;
            let dir = tempfile::Builder::new()
                .permissions(fs::Permissions::from_mode(0o700))
                .tempdir()?;
            let raw = dir.path().join("raw");
            checked(
                Command::new("qemu-img")
                    .args(["convert", "-f", "qcow2", "-O", "raw"])
                    .arg(fs::canonicalize(image)?)
                    .arg(&raw),
            )?;
            backend.import(target, &fs::File::open(raw)?)?;
        }
        [cmd, dir] if cmd == "pack" => {
            disk::pack(&Store::open(&home()?, false)?, Path::new(dir))?;
        }
        [cmd, key, token] if cmd == "recover" => {
            let home = home()?;
            let guard = lock(&home, target(key)?.0)?;
            guard.try_lock().context("computer still active here")?;
            let backend = Backend::new(&home, false)?;
            disk::Entry::read(&backend.store, key)?.recover(&backend, &home, key, token)?;
        }
        _ => bail!("{SERVER}"),
    }
    Ok(ExitCode::SUCCESS)
}

pub fn dispatch(args: &[String], pool: &[&str]) -> Result<ExitCode> {
    match args {
        [cmd, name, opts @ ..] if cmd == "run" => {
            let discard = opts.first().is_some_and(|s| s == "--discard");
            let (rest, network) = policy(&opts[usize::from(discard)..]);
            ensure!(rest.len() > 1 && rest[0] == "--", "{HELP}");
            let args = &rest[1..];
            return Ok(run_once(name, discard, args, network).unwrap_or_else(|e| {
                let _ = writeln!(std::io::stderr(), "ortam run: {e:#}");
                ExitCode::from(125)
            }));
        }
        [cmd] if cmd == "ls" => {
            let store = Store::open(&home()?, false)?;
            let names = store.computers()?;
            if names.is_empty() {
                store.confirm_store()?;
            }
            let names = names
                .into_par_iter()
                .map(|name| Ok(disk::Entry::read(&store, &name)?.state().map(|_| name)))
                .collect::<Result<Vec<_>>>()?;
            for name in names.into_iter().flatten() {
                writeln!(std::io::stdout(), "{name}")?;
            }
        }
        [cmd, key, opts @ ..] if cmd == "inspect" => {
            ensure!(opts.is_empty() || opts == ["--live"], "{HELP}");
            let live = !opts.is_empty();
            let (name, pin) = target(key)?;
            let home = home()?;
            let store = Store::open(&home, false)?;
            let entry = disk::Entry::read(&store, name)?;
            let head = entry.head();
            let state = entry.state();
            let matches = pin.is_none_or(|id| id == head.id);
            if state.is_none() || !matches {
                let error = if state.is_none() {
                    store.confirm_store()?;
                    "missing"
                } else {
                    "replaced"
                };
                writeln!(std::io::stdout(), "{}", json!({"name":name,"error":error}))?;
            }
            let state = state.context("no such computer")?;
            ensure!(matches, "{name} has been replaced");
            let mut record = json!({
                "name": name, "state": state, "id": head.id, "config": head.config,
                "runner": head.runner(), "recovery": head.recovery(), "revision": head.number()
            });
            if live {
                record["live"] = head
                    .claim()
                    .map(|_| {
                        live_status(&home, pool, &store, name, head)
                            .unwrap_or_else(|_| "unknown".into())
                    })
                    .into();
            }
            writeln!(std::io::stdout(), "{record}")?;
        }
        [cmd, names @ ..] if cmd == "delete" && !names.is_empty() => {
            let home = home()?;
            let store = Store::open(&home, false)?;
            let targets = names
                .iter()
                .map(|arg| target(arg))
                .collect::<Result<Vec<_>>>()?;
            let mut seen = std::collections::BTreeSet::new();
            ensure!(
                targets.iter().all(|(name, _)| seen.insert(name)),
                "expected distinct delete targets"
            );
            for ((name, expected), key) in targets.into_iter().zip(names) {
                let _guard = if pool.is_empty() {
                    if let Some(vm) = local(&home, key)? {
                        request(&vm, Control::Delete)?;
                        continue;
                    }
                    let guard = lock(&home, name)?;
                    guard
                        .try_lock()
                        .context("stop the computer before deleting")?;
                    Some(guard)
                } else {
                    None
                };
                let entry = disk::Entry::read(&store, name)?;
                let head = entry.head();
                if entry.state().is_none() {
                    if head.current().is_none() {
                        store.confirm_store()?;
                    }
                    continue;
                }
                ensure!(
                    expected.is_none_or(|id| id == head.id),
                    "{name} has been replaced"
                );
                if !pool.is_empty() && head.claim().is_some() {
                    fleet::apply(
                        fleet::owner(pool, head)?,
                        &store.identity()?,
                        &[cmd.clone(), format!("{name}@{}", head.id)],
                    )?;
                } else {
                    entry.delete(&store)?;
                }
            }
        }
        [cmd] if cmd == "ps" || cmd == "__probe" => {
            let home = home()?;
            if env::var_os("ORTAM_FLEET_STORE").is_some() {
                Store::open(&home, false)?;
            }
            if cmd == "__probe" {
                writeln!(std::io::stdout(), "{}", portable::machine()?)?;
            }
            for entry in fs::read_dir(&home)? {
                let file = entry?.file_name();
                if let Some(name) = file.to_str().and_then(|v| v.strip_suffix(".live"))
                    && let Some(vm) = local(&home, name)
                        .with_context(|| format!("cannot verify runner for {name}"))?
                {
                    writeln!(
                        std::io::stdout(),
                        "{name}\t{}\t{}\t{}",
                        vm.config.memory,
                        vm.config.cpus,
                        vm.state
                    )?;
                }
            }
        }
        [cmd, name, opts @ ..] if cmd == "__run" => serve(&home()?, name, opts)?,
        [cmd, name] if cmd == "__capture" => {
            write!(std::io::stdout(), "{}", capture(&home()?, name)?)?
        }
        [cmd, name, children @ ..] if cmd == "fork" => fork(&home()?, name, children, pool)?,
        [cmd, key, opts @ ..] if cmd == "up" => {
            let home = home()?;
            let (name, _) = target(key)?;
            let (opts, json) = json_output(opts);
            let id = start(&home, key, opts)?;
            if json {
                writeln!(std::io::stdout(), "{}", json!({"name":name,"id":id}))?;
            }
        }
        [cmd, name, opts @ ..] if cmd == "exec" || cmd == "__connect" => {
            let vm = current(&home()?, name)?;
            ensure!(
                matches!(
                    vm.state,
                    Status::Running | Status::Login | Status::Checking { .. } | Status::Stopping
                ),
                "{name} is {}",
                vm.state
            );
            let id = vm.session;
            let mut guest = match (cmd.as_str(), opts) {
                ("exec", [sep, _, ..]) if sep == "--" => {
                    guest_command(&vm.dir, &vm.port, &opts[1..], false)
                }
                ("exec", [flag, sep, _, ..]) if flag == "--tty" && sep == "--" => {
                    guest_command(&vm.dir, &vm.port, &opts[2..], tty(args))
                }
                ("__connect", []) => {
                    writeln!(std::io::stdout(), "{id}")?;
                    return Ok(ExitCode::SUCCESS);
                }
                ("__connect", [port, expected]) => {
                    ensure!(&id == expected, "session ended, reopen preview");
                    let port = port.parse::<u16>()?;
                    guest_ssh(&vm.dir, &vm.port, &["-W", &format!("127.0.0.1:{port}")])
                }
                _ => bail!("{HELP}"),
            };
            return Err(guest.exec().into());
        }
        [cmd, name, copy, opts @ ..] if cmd == "save" => {
            let (opts, json) = json_output(opts);
            valid(copy)?;
            let home = home()?;
            let id = if let [flag, key] = opts {
                ensure!(flag == "--request", "{HELP}");
                Backend::new(&home, false)?.provision(name, copy, key)?
            } else if !opts.is_empty() {
                bail!("{HELP}");
            } else if let Some(vm) = local(&home, name)? {
                if !json {
                    request(&vm, Control::Save(copy.clone()))?;
                    return Ok(ExitCode::SUCCESS);
                }
                request(&vm, Control::SaveJson(copy.clone()))?
            } else {
                let backend = Backend::new(&home, false)?;
                let (disk, config, _, _) = disk::Entry::read(&backend.store, name)?.snapshot()?;
                backend.copy(copy, &disk, config)?
            };
            if json {
                writeln!(std::io::stdout(), "{}", json!({"name":copy,"id":id}))?;
            }
        }
        [cmd, key] if cmd == "stop" || cmd == "suspend" => {
            let home = home()?;
            let name = target(key)?.0;
            if let Some(vm) = local(&home, key)? {
                request(
                    &vm,
                    if cmd == "stop" {
                        Control::Stop
                    } else {
                        Control::Suspend
                    },
                )?;
            } else {
                let state = disk::Entry::read(&Store::open(&home, false)?, key)?.state();
                ensure!(
                    matches!(
                        (cmd.as_str(), state),
                        ("stop", Some("stopped")) | ("suspend", Some("suspended"))
                    ),
                    "{name} is not running here"
                );
            }
        }
        _ => bail!("{HELP}"),
    }
    Ok(ExitCode::SUCCESS)
}
