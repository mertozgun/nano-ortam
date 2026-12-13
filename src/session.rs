use super::*;
use crate::{
    disk::{self, Backend, Config, Disk, Phase},
    store::Store,
};
use rustix::event::{PollFd, PollFlags, Timespec, poll};
use serde::{Deserialize, Serialize};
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
pub const HELP: &str =
    "ortam up NAME [--from SAVE] [--memory MiB] [--cpus N] [--internet | --offline] [--ephemeral]
ortam exec NAME [--tty] -- COMMAND ... | exec NAME
ortam read NAME PATH | write NAME PATH < FILE
ortam preview NAME PORT
ortam ps | inspect NAME | delete NAME[@ID] ...
ortam save NAME SAVE | stop NAME [SAVE]
ortam suspend NAME | up NAME --recover
ortam fork NAME [--ephemeral | --from-template] [--internet | --offline] CHILD ...
ortam template NAME
ortam run [--internet | --offline] NAME [--from SAVE] -- COMMAND ...
ortam run [--internet] --from SAVE -- COMMAND ...
ortam import SAVE IMAGE.qcow2 | ls";

#[derive(Default, Serialize, Deserialize)]
pub struct Live {
    pub session: String,
    id: String,
    pub memory: u32,
    pub cpus: u32,
    pub balloon: bool,
    pub port: String,
    pub dir: PathBuf,
    store: String,
    pub state: String,
    pub ephemeral: bool,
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
pub(crate) fn target(arg: &str) -> Result<(&str, Option<&str>)> {
    let (name, id) = match arg.split_once('@') {
        Some((name, id)) => {
            ensure!(
                id.len() == 32 && id.bytes().all(|c| c.is_ascii_hexdigit()),
                "invalid computer id"
            );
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
fn current(home: &Path, name: &str) -> Result<Live> {
    local(home, name)?.with_context(|| format!("{name} is not running"))
}
fn local(home: &Path, name: &str) -> Result<Option<Live>> {
    let f = lock(home, name)?;
    match f.try_lock_shared() {
        Err(fs::TryLockError::WouldBlock) => {}
        Ok(()) => return Ok(None),
        Err(e) => return Err(e.into()),
    }
    let vm: Live = serde_json::from_slice(
        &fs::read(home.join(format!("{name}.live"))).context("runner is starting")?,
    )?;
    ensure!(
        vm.store == Store::open(home, false)?.identity()?,
        "runner is using a different store"
    );
    Ok(Some(vm))
}
fn start(home: &Path, name: &str, args: &[String]) -> Result<()> {
    valid(name)?;
    let log = home.join(format!("{name}.log"));
    let mut runner = Command::new(env::current_exe()?);
    if env::var("ORTAM_STORE").is_ok_and(|s| s.starts_with("s3://")) {
        if env::var_os("RAYON_NUM_THREADS").is_none() {
            runner.env("RAYON_NUM_THREADS", "16");
        }
        #[cfg(all(target_os = "linux", target_env = "gnu"))]
        if env::var_os("MALLOC_MMAP_THRESHOLD_").is_none() {
            runner.env("MALLOC_MMAP_THRESHOLD_", "131072");
        }
    }
    let mut child = runner
        .args(["__run", name])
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
    ensure!(msg.starts_with("Ready "), "{}", msg.trim());
    let _ = write!(std::io::stderr(), "{msg}");
    Ok(())
}

impl Live {
    fn new(config: Config) -> Self {
        Self {
            session: disk::id(),
            cpus: config.cpus,
            memory: config.memory,
            ..Self::default()
        }
    }
}
fn workspace(home: &Path) -> std::io::Result<tempfile::TempDir> {
    tempfile::Builder::new()
        .prefix(".vm-")
        .permissions(fs::Permissions::from_mode(0o700))
        .tempdir_in(home)
}
fn serve_disk(dir: &Path, disk: &Disk) -> Result<std::thread::JoinHandle<Result<()>>> {
    let socket = UnixListener::bind(dir.join("disk.sock"))
        .context("binding disk socket, use a short ORTAM_HOME path")?;
    let device = disk.clone();
    Ok(std::thread::spawn(move || {
        nbd::serve(socket, device.size(), device)
    }))
}
fn guest_command(dir: &Path, port: &str, args: &[String], tty: bool) -> Command {
    let mut c = guest_ssh(dir, port, if tty { &["-t"] } else { &["-T"] });
    c.arg(fleet::shell_words(args));
    c
}
enum Run<'a> {
    Disposable(&'a str),
    Environment(&'a str, Option<&'a str>),
}
fn run_once(source: Run<'_>, args: &[String], network: Option<bool>) -> Result<ExitCode> {
    let home = home()?;
    let tmp = workspace(&home)?;
    let dir = tmp.path();
    let backend = Backend::new(&home, false)?;
    let (mut disk, commit) = match source {
        Run::Disposable(base) => {
            valid(base)?;
            (Disk::open(backend, base, dir, false)?, None)
        }
        Run::Environment(name, from) => {
            valid(name)?;
            if let Some(base) = from {
                valid(base)?;
            }
            let (disk, head) = Disk::environment(backend, name, from, dir)?;
            (disk, Some((name, head)))
        }
    };
    let io = serve_disk(dir, &disk)?;
    let config = commit.as_ref().map(|(_, h)| h.config).unwrap_or_default();
    let mut live = Live::new(config);
    seed(dir, &live.session)?;
    live.balloon = kvm();
    live.ephemeral = true;
    let mut vm = launch(
        dir,
        &mut live,
        network.unwrap_or(config.internet),
        None,
        || Ok(()),
    )?;
    disk.check()?;
    disk.ready();
    let mut child = ChildGuard(guest_command(dir, &live.port, args, false).spawn()?);
    loop {
        disk.check()?;
        if let Some(status) = child.0.try_wait()? {
            disk.check()?;
            if status.success()
                && let Some((name, head)) = commit
            {
                shutdown(dir, &live, &mut vm)?;
                io.join()
                    .map_err(|_| anyhow::anyhow!("disk worker failed"))??;
                disk.commit(head, &home)?;
                let _ = writeln!(std::io::stderr(), "Committed {name}");
            }
            return Ok(ExitCode::from(status.code().unwrap_or(255) as u8));
        }
        sleep(Duration::from_millis(10));
    }
}

fn copy_machine(from: &Path, to: &Path, private: bool) -> Result<()> {
    for file in portable::FILES {
        fs::copy(from.join(file), to.join(file))?;
    }
    let source = from.join("memory");
    let target = to.join("memory");
    if private {
        fs::hard_link(source, target)?;
    } else if cfg!(target_os = "linux") {
        checked(
            Command::new("cp")
                .args(["--sparse=always", "--reflink=never", "--"])
                .arg(source)
                .arg(target),
        )?;
    } else {
        fs::copy(source, target)?;
    }
    Ok(())
}

#[cfg(target_os = "linux")]
fn volatile_ram(dir: &Path) -> Result<std::os::fd::OwnedFd> {
    use rustix::fs::{MemfdFlags, memfd_create};
    use std::os::{fd::AsRawFd, unix::fs::symlink};
    let ram = memfd_create("ortam-ram", MemfdFlags::CLOEXEC)?;
    symlink(
        format!("/proc/{}/fd/{}", std::process::id(), ram.as_raw_fd()),
        dir.join("memory"),
    )?;
    Ok(ram)
}

fn stage_local(saved: &Path, dir: &Path, live: &Live, disk: &Disk) -> Result<()> {
    ensure!(
        fs::read_to_string(saved.join("disk"))? == disk.fingerprint()?,
        "disk checkpoint mismatch"
    );
    ensure!(
        fs::metadata(saved.join("memory"))?.len() == u64::from(live.memory) << 20,
        "invalid memory size"
    );
    copy_machine(saved, dir, live.private_memory())
}

fn request(vm: &Live, action: &str, target: &str, expected: &str) -> Result<String> {
    let mut socket = UnixStream::connect(vm.dir.join("control"))?;
    write!(socket, "{action} {target}")?;
    socket.shutdown(std::net::Shutdown::Write)?;
    let mut msg = String::new();
    socket.read_to_string(&mut msg)?;
    ensure!(msg.starts_with(expected), "{action} unconfirmed: {msg}");
    let _ = write!(std::io::stderr(), "{msg}");
    Ok(msg)
}

pub(crate) fn branches<'a>(
    name: &str,
    children: &'a [String],
) -> Result<(&'static str, &'a [String], Option<&'a String>)> {
    valid(name)?;
    let (mode, children) = match children {
        [flag, rest @ ..] if flag == "--ephemeral" => ("--private-branch", rest),
        [flag, rest @ ..] if flag == "--from-template" => ("--template-branch", rest),
        _ => ("--branch", children),
    };
    let (children, network) = match children {
        [flag, rest @ ..] if matches!(flag.as_str(), "--internet" | "--offline") => {
            (rest, Some(flag))
        }
        _ => (children, None),
    };
    ensure!(!children.is_empty(), "{HELP}");
    for (i, child) in children.iter().enumerate() {
        valid(child)?;
        ensure!(
            child != name && !children[..i].contains(child),
            "expected distinct child names"
        );
    }
    Ok((mode, children, network))
}

fn capture(home: &Path, name: &str) -> Result<(tempfile::TempDir, bool)> {
    let parent = current(home, name)?;
    ensure!(
        !parent.ephemeral && parent.state == "running",
        "expected a running computer"
    );
    let temp = tempfile::Builder::new()
        .prefix(&format!(".fork-{}", disk::id()))
        .rand_bytes(0)
        .permissions(fs::Permissions::from_mode(0o700))
        .tempdir_in(home)?;
    let token = temp.path().file_name().unwrap().to_str().unwrap();
    let capture = request(&parent, "fork", token, "Captured ")?;
    Ok((temp, capture.trim_end().ends_with(", parent running")))
}

fn template(home: &Path, name: &str) -> Result<()> {
    valid(name)?;
    let path = home.join(format!("{name}.template"));
    ensure!(!path.try_exists()?, "template already exists");
    let (temp, running) = capture(home, name)?;
    ensure!(running, "parent unconfirmed, check ortam ps");
    for entry in fs::read_dir(temp.path())? {
        fs::File::open(entry?.path())?.sync_all()?;
    }
    fs::File::open(temp.path())?.sync_all()?;
    fs::rename(temp.path(), path)?;
    fs::File::open(home)
        .and_then(|f| f.sync_all())
        .context("template published but local durability unconfirmed")?;
    Ok(())
}

fn fork(home: &Path, name: &str, children: &[String]) -> Result<()> {
    use rayon::prelude::*;
    let (mode, children, network) = branches(name, children)?;
    for child in children {
        lock(home, child)?
            .try_lock_shared()
            .with_context(|| format!("{child} already in use"))?;
    }
    let stored = if mode != "--template-branch" && local(home, name)?.is_none() {
        let store = Store::open(home, false)?;
        let parent = disk::Head::read(&store, name)?;
        ensure!(
            matches!(parent.state(), Some("stopped" | "suspended")),
            "no stopped or suspended computer to fork"
        );
        parent.current()
    } else {
        None
    };
    let captured = if mode == "--template-branch" || stored.is_some() {
        None
    } else {
        Some(capture(home, name)?)
    };
    let token = match &captured {
        Some((temp, _)) => temp.path().file_name().unwrap().to_str().unwrap(),
        None => name,
    };
    let mut args = match stored {
        Some(key) => vec![
            if mode == "--branch" {
                "--stored-branch"
            } else {
                "--stored-private"
            }
            .into(),
            key,
        ],
        None => vec![mode.into(), token.into()],
    };
    args.extend(network.cloned());
    let failures = children
        .par_iter()
        .map(|child| match start(home, child, &args) {
            Ok(()) => 0,
            Err(e) => {
                let _ = writeln!(std::io::stderr(), "{child}: {e:#}");
                1
            }
        })
        .sum::<usize>();
    ensure!(
        failures == 0,
        "{failures} starts unconfirmed, check ortam ps"
    );
    ensure!(
        captured.is_none_or(|(_, running)| running),
        "children ready but parent unconfirmed, check ortam ps"
    );
    Ok(())
}

fn serve(home: &Path, name: &str, args: &[String]) -> Result<()> {
    let started = Instant::now();
    let guard = lock(home, name)?;
    guard.try_lock().context("name already in use")?;
    let registry = home.join(format!("{name}.live"));
    if registry.try_exists()? {
        fs::remove_file(&registry)?;
    }
    let mut base = None;
    let backend = Backend::new(home, false)?;
    let mut head = disk::Head::read(&backend.store, name)?;
    let mut config = head.config;
    let mut network = None;
    let mut resize = false;
    let mut live = Live::new(config);
    let mut inherited = None;
    let mut branch = None;
    let recover = args == ["--recover"];
    let mut opts = args.iter();
    while let Some(opt) = opts.next() {
        match opt.as_str() {
            "--from" => {
                let save = opts.next().context("expected save name")?;
                valid(save)?;
                base = Some(save.clone());
            }
            "--memory" => {
                resize = true;
                config.memory = opts.next().context("expected MiB")?.parse()?;
            }
            "--cpus" => {
                resize = true;
                config.cpus = opts.next().context("expected CPU count")?.parse()?;
            }
            "--branch" | "--private-branch" | "--template-branch"
                if args[0] == *opt
                    && (args.len() == 2
                        || (args.len() == 3
                            && matches!(args[2].as_str(), "--internet" | "--offline"))) =>
            {
                let saved = if opt == "--template-branch" {
                    let name = opts.next().context("missing template name")?;
                    valid(name)?;
                    home.join(format!("{name}.template"))
                } else {
                    let token = opts
                        .next()
                        .and_then(|s| s.strip_prefix(".fork-"))
                        .context("missing fork token")?;
                    valid(token)?;
                    home.join(format!(".fork-{token}"))
                };
                let (cfg, balloon, origin): (Config, bool, String) =
                    serde_json::from_slice(&fs::read(saved.join("config"))?)?;
                config = cfg;
                live.balloon = balloon;
                base = Some(origin);
                live.ephemeral = opt != "--branch";
                branch = Some(saved);
            }
            "--stored-branch" | "--stored-private" if args[0] == *opt => {
                live.ephemeral = opt == "--stored-private";
                let key = opts.next().context("missing parent")?;
                let (manifest, cfg, phase, _): disk::Record =
                    serde_json::from_slice(&backend.store.get(key)?)?;
                ensure!(
                    !matches!(phase, Phase::Running(_)),
                    "cannot copy a running claim"
                );
                config = cfg;
                inherited = Some((manifest, phase));
                base = Some("base".into());
            }
            "--recover" if recover => {}
            "--internet" | "--offline" => {
                ensure!(network.is_none(), "choose one network policy");
                network = Some(opt == "--internet");
            }
            "--ephemeral" => {
                live.ephemeral = true;
                base.get_or_insert_with(|| "base".into());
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
    live.memory = config.memory;
    live.cpus = config.cpus;
    let internet = config.internet;
    let origin = head.base(base.as_deref())?;
    let tmp = workspace(home)?;
    let dir = tmp.path();
    let copied = inherited.is_some();
    let (mut disk, phase) = if let Some((manifest, phase)) = inherited {
        let load = if matches!(phase, Phase::Suspended(_)) {
            disk::Load::Resume
        } else {
            disk::Load::Boot
        };
        (Disk::mapped(backend.clone(), manifest, dir, load)?, phase)
    } else if head.state().is_some() || recover {
        head.load(&backend, home, dir, recover)?
    } else {
        (
            Disk::open(backend.clone(), &origin, dir, branch.is_some())?,
            Phase::Stopped,
        )
    };
    head.config = config;
    live.id = head.id.clone();
    let image = if let Phase::Suspended(saved) = phase {
        ensure!(!resize, "stop the computer before resizing");
        live.balloon = saved.balloon;
        if !copied {
            live.session.clone_from(&saved.session);
        }
        Some(saved)
    } else {
        if branch.is_none() {
            live.balloon = kvm() && (internet || live.ephemeral);
        }
        None
    };
    let head = (!live.ephemeral).then(|| Arc::new(Mutex::new(head)));
    disk.live = head.clone();
    live.dir = dir.into();
    live.store = backend.store.identity()?;
    let record = |live: &Live| -> Result<()> {
        let mut temp = tempfile::NamedTempFile::new_in(home)?;
        serde_json::to_writer(temp.as_file_mut(), live)?;
        temp.persist(&registry)?;
        Ok(())
    };
    live.state = "starting".into();
    record(&live)?;
    ensure!(
        env::var_os("AWS_SESSION_TOKEN").is_none() || !backend.store.remote(),
        "live sessions require long-lived S3 credentials"
    );
    let ram = backend.for_memory();
    let mut memory = image
        .map(|img| img.stage(&ram, dir, live.memory))
        .transpose()?;
    #[cfg(target_os = "linux")]
    let writable = !live.ephemeral || branch.is_some() && !live.private_memory();
    #[cfg(target_os = "linux")]
    let mut backing = (memory.is_none()
        && writable
        && env::var_os("ORTAM_MEMFD").as_deref() == Some("1".as_ref()))
    .then(|| volatile_ram(dir))
    .transpose()?;
    if let Some(saved) = &branch {
        stage_local(saved, dir, &live, &disk)?;
        disk.inherit(saved)?;
        if !live.ephemeral {
            disk.snapshot(home)?;
        }
    } else if memory.is_none() {
        seed(dir, &live.session)?;
    }
    let io = serve_disk(dir, &disk)?;
    let listener = UnixListener::bind(dir.join("control"))?;
    listener.set_nonblocking(true)?;
    let machine = portable::machine()?;
    let claim = || -> Result<()> {
        if let Some(h) = &head {
            let mut h = h.lock().unwrap();
            h.phase = Phase::Running(disk::id());
            h.advance(&disk)?;
        }
        Ok(())
    };
    let source = if live.ephemeral && branch.is_none() && memory.is_none() {
        None
    } else if memory.is_some() {
        Some(if copied {
            resume::Source::Branch
        } else {
            resume::Source::Wake
        })
    } else if branch.is_some() {
        Some(resume::Source::Branch)
    } else {
        Some(resume::Source::Boot)
    };
    let mut vm = launch(dir, &mut live, internet, source, claim)
        .with_context(|| format!("starting {name}"))?;

    disk.check()?;
    disk.ready();
    if let Some(m) = &memory {
        m.check()?;
        m.ready();
    }
    record(&live)?;
    let status = if live.state == "running" {
        "Ready"
    } else {
        "Resumed with login and clock unconfirmed, retry exec for"
    };
    let _ = writeln!(
        std::io::stdout(),
        "{status} {name} in {:.2}s, {} compressed block bytes fetched{}",
        started.elapsed().as_secs_f64(),
        backend.bytes(),
        if memory.is_some() {
            format!(", {} compressed RAM bytes fetched", ram.bytes())
        } else {
            String::new()
        }
    );
    let mut io = Some(io);
    let mut stopped = false;
    let mut shutdown_requested = false;
    let mut login = Instant::now();

    loop {
        let status = vm.0.try_wait()?;
        let exited = !stopped && status.is_some();
        let healthy = disk.check().and_then(|_| {
            if !stopped
                && status.is_none_or(|s| !s.success())
                && let Some(m) = &memory
            {
                m.check()?;
            }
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
        if exited && live.ephemeral && !shutdown_requested {
            fs::remove_file(&registry)?;
            return Ok(());
        }
        if exited {
            stopped = true;
            live.state = "unsaved".into();
            let _ = record(&live);
        }
        if live.state == "unconfirmed" && login.elapsed() >= Duration::from_secs(5) {
            if matches!(ready(dir, &live.port, true), Ok(true)) {
                live.state = "running".into();
                let _ = record(&live);
            } else if let Err(err) = resume::recover(dir) {
                let _ = writeln!(
                    std::io::stderr(),
                    "checking guest after failed login: {err:#}"
                );
            }
            login = Instant::now();
        }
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
        let (action, save) = if let Some(s) = client.as_mut() {
            let mut line = String::new();
            if s.set_nonblocking(false).is_err()
                || s.set_read_timeout(Some(Duration::from_secs(3))).is_err()
                || s.take(256).read_to_string(&mut line).is_err()
            {
                continue;
            }
            let Some((action, target)) = line.split_once(' ') else {
                continue;
            };
            if line == "discard .ephemeral" && live.ephemeral {
                drop(vm);
                memory.take();
                fs::remove_file(&registry)?;
                tmp.close()?;
                drop(guard);
                writeln!(s, "Discarded {name}")?;
                return Ok(());
            }
            let target = if action == "fork" {
                let Some(token) = target.strip_prefix(".fork-") else {
                    continue;
                };
                token
            } else {
                target
            };
            if valid(target).is_err() {
                continue;
            }
            (action.to_owned(), target.to_owned())
        } else if !live.ephemeral && exited {
            ("stop".to_owned(), name.to_owned())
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
        let suspend = action == "suspend";
        let deleting = action == "delete";
        let automatic = client.is_none() || action == "commit" || deleting;
        let stop = action == "stop" || action == "commit" || suspend || deleting;
        let mut conflict = None;
        let mut checkpoint = String::new();
        let mut freezing = false;
        let mut result = (|| -> Result<usize> {
            disk.check()?;
            if !automatic && stop && !suspend {
                backend.store.available(&save)?;
            }
            if action == "fork" {
                ensure!(
                    !live.ephemeral && !stopped,
                    "fork needs a running persistent computer"
                );
                let path = home.join(format!(".fork-{save}"));
                freezing = true;
                return resume::freeze(dir, true, || {
                    let basis = head
                        .as_ref()
                        .context("missing computer")?
                        .lock()
                        .unwrap()
                        .basis();
                    fs::write(
                        path.join("config"),
                        serde_json::to_vec(&(config, live.balloon, basis))?,
                    )?;
                    fs::write(path.join("disk"), disk.fingerprint()?)?;
                    disk.capture(&path)?;
                    copy_machine(dir, &path, false)?;
                    Ok(0)
                });
            }
            if suspend {
                ensure!(
                    !live.ephemeral && !stopped,
                    "temporary workers cannot suspend"
                );
                checked(ssh(dir, &live.port).arg("sync").stdin(Stdio::null()))?;
                freezing = true;
                return resume::freeze(dir, false, || {
                    let img =
                        portable::Image::prepare(&ram, dir, &live, memory.as_mut(), &machine)?;
                    let mut h = head.as_ref().context("missing computer")?.lock().unwrap();
                    conflict = h.suspend(&mut disk, home, img)?;
                    h.phase = Phase::Stopped;
                    Ok(0)
                });
            }
            if stop {
                if !stopped {
                    shutdown_requested = true;
                    shutdown(dir, &live, &mut vm)?;
                    stopped = true;
                    live.state = "unsaved".into();
                    let _ = record(&live);
                }
                ensure!(vm.0.wait()?.success(), "guest failed");
                memory = None;
                #[cfg(target_os = "linux")]
                backing.take();
                let _ = fs::remove_file(dir.join("memory"));
                if let Some(thread) = io.take() {
                    thread
                        .join()
                        .map_err(|_| anyhow::anyhow!("disk worker failed"))??;
                }
            } else {
                ensure!(!stopped, "use stop to retry checkpoint");
                checked(ssh(dir, &live.port).arg("sync").stdin(Stdio::null()))?;
            }
            let mut owner = head.as_ref().map(|h| h.lock().unwrap());
            if deleting {
                owner
                    .as_ref()
                    .context("missing computer")?
                    .tombstone(&backend.store)?;
                return Ok(0);
            }
            if stop && let Some(h) = owner.as_mut() {
                h.phase = Phase::Stopped;
            }
            let result = if automatic {
                owner
                    .as_mut()
                    .context("missing computer")?
                    .checkpoint(&mut disk, home)
            } else {
                match owner.as_mut() {
                    Some(h) => h.save(&mut disk, &save, home),
                    None => disk.save(&save, home),
                }
                .map(|count| (count, save.clone(), None))
            };
            let (count, target, failed) = result.with_context(|| {
                if stopped {
                    let suffix = if automatic { "" } else { " NEW_NAME" };
                    format!("guest stopped, restore storage and retry ortam stop {name}{suffix}")
                } else {
                    "checkpoint failed".to_owned()
                }
            })?;
            checkpoint = target;
            conflict = failed;
            Ok(count)
        })();
        if freezing
            && (result.is_err() || !suspend)
            && !matches!(ready(dir, &live.port, true), Ok(true))
        {
            let msg = "guest login and clock sync unconfirmed";
            result = result.context(msg);
            login = Instant::now();
            live.state = "unconfirmed".into();
            let _ = record(&live);
        }
        let done = stop && result.is_ok();
        let response = match result {
            Ok(_) if deleting => format!("Deleted {name}"),
            Ok(_) if action == "fork" => format!("Captured {name}, parent {}", live.state),
            Ok(_) if suspend => match conflict {
                Some(e) => format!("Error: suspension unconfirmed: {e:#}"),
                None => format!("Suspended {name}"),
            },
            Ok(n) => match conflict {
                Some(e) => format!(
                    "Error: saved as {checkpoint}, latest revision of {name} unconfirmed: {e:#}"
                ),
                None if automatic => format!("Committed {name} ({n} touched blocks)"),
                None => format!("Saved {save} ({n} changed blocks)"),
            },
            Err(e) => format!("Error: {e:#}"),
        };
        let reply = |response: String, release: Option<fs::File>| {
            drop(release);
            let _ = writeln!(std::io::stderr(), "{response}");
            if let Some(mut s) = client {
                let _ = writeln!(s, "{response}");
            }
        };
        if done {
            drop(vm);
            let _ = fs::remove_file(registry);

            reply(response, Some(guard));
            return Ok(());
        }
        reply(response, None);
    }
}
pub fn tty(args: &[String]) -> bool {
    matches!(args, [cmd, _, flag, ..] if cmd=="exec" && flag=="--tty")
        && std::io::stdin().is_terminal()
}

pub fn dispatch(args: &[String]) -> Result<ExitCode> {
    match args {
        [cmd, opts @ ..] if cmd == "run" => {
            let (opts, network) = match opts {
                [flag, rest @ ..] if matches!(flag.as_str(), "--internet" | "--offline") => {
                    (rest, Some(flag == "--internet"))
                }
                _ => (opts, None),
            };
            let (source, args) = match opts {
                [flag, save, sep, _, ..] if flag == "--from" && sep == "--" => {
                    (Run::Disposable(save), &opts[3..])
                }
                [name, sep, _, ..] if sep == "--" => (Run::Environment(name, None), &opts[2..]),
                [name, flag, save, sep, _, ..] if flag == "--from" && sep == "--" => {
                    (Run::Environment(name, Some(save)), &opts[4..])
                }
                _ => bail!("{HELP}"),
            };
            return Ok(run_once(source, args, network).unwrap_or_else(|e| {
                let _ = writeln!(std::io::stderr(), "ortam run: {e:#}");
                ExitCode::from(125)
            }));
        }
        [cmd, name, image] if cmd == "import" => {
            valid(name)?;
            let home = home()?;
            let backend = Backend::new(&home, true)?;
            backend.store.available(name)?;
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
            backend.import(name, &fs::File::open(raw)?)?;
        }
        [cmd] if cmd == "ls" => {
            let store = Store::open(&home()?, false)?;
            for name in store.computers()? {
                if disk::Head::read(&store, &name)?.state().is_none() {
                    continue;
                }
                println!("computer\t{name}");
            }
            for name in store.list_saves()? {
                println!("save\t{name}");
            }
        }
        [cmd, name] if cmd == "inspect" => {
            valid(name)?;
            let head = disk::Head::read(&Store::open(&home()?, false)?, name)?;
            let state = head.state().context("no such computer")?;
            println!(
                "{}",
                serde_json::json!({"name":name,"state":state,"id":head.id,"config":head.config,"revision":head.current()})
            );
        }
        [cmd, names @ ..] if cmd == "delete" && !names.is_empty() => {
            let home = home()?;
            let store = Store::open(&home, false)?;
            let targets = names
                .iter()
                .map(|arg| target(arg))
                .collect::<Result<Vec<_>>>()?;
            for (name, expected) in targets {
                let check = |id: &str| -> Result<()> {
                    ensure!(expected.is_none_or(|e| e == id), "{name} has been replaced");
                    Ok(())
                };
                if let Some(vm) = local(&home, name)? {
                    check(&vm.id)?;
                    if vm.ephemeral {
                        request(&vm, "discard", ".ephemeral", "Discarded ")?;
                    } else {
                        request(&vm, "delete", name, "Deleted ")?;
                    }
                    continue;
                }
                let lock = lock(&home, name)?;
                lock.try_lock()
                    .context("stop the computer before deleting")?;
                let head = disk::Head::read(&store, name)?;
                if head.state().is_some() {
                    check(&head.id)?;
                }
                head.delete(&store)?;
            }
        }
        [cmd] if cmd == "ps" => {
            let home = home()?;
            for entry in fs::read_dir(&home)? {
                let file = entry?.file_name();
                if let Some(name) = file.to_str().and_then(|v| v.strip_suffix(".live"))
                    && let Ok(vm) = current(&home, name)
                {
                    println!(
                        "{name}\t{}\t{}\t{}{}",
                        vm.memory,
                        vm.cpus,
                        vm.state,
                        if vm.ephemeral { "\tephemeral" } else { "" }
                    );
                }
            }
        }
        [cmd, name, opts @ ..] if cmd == "__run" => serve(&home()?, name, opts)?,
        [cmd, name] if cmd == "template" => template(&home()?, name)?,
        [cmd, name, children @ ..] if cmd == "fork" => fork(&home()?, name, children)?,
        [cmd, name, opts @ ..] if cmd == "up" => {
            ensure!(
                opts.first().is_none_or(|s| !matches!(
                    s.as_str(),
                    "--branch"
                        | "--private-branch"
                        | "--template-branch"
                        | "--stored-branch"
                        | "--stored-private"
                )),
                "{HELP}"
            );
            let home = home()?;
            if opts.is_empty()
                && let Some(vm) = local(&home, name)?
            {
                ensure!(
                    vm.state == "running" && !vm.ephemeral,
                    "name already in use"
                );
                checked(ssh(&vm.dir, &vm.port).arg("true").stdin(Stdio::null()))?;
            } else {
                start(&home, name, opts)?;
            }
        }
        [cmd, name, opts @ ..] if cmd == "exec" || cmd == "__connect" => {
            let vm = current(&home()?, name)?;
            ensure!(
                matches!(vm.state.as_str(), "running" | "unconfirmed"),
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
                    println!("{id}");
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
        [cmd, name, opts @ ..] if cmd == "save" || cmd == "stop" || cmd == "suspend" => {
            let vm = current(&home()?, name)?;
            if cmd == "stop" && opts.is_empty() && vm.ephemeral {
                request(&vm, "discard", ".ephemeral", "Discarded ")?;
                return Ok(ExitCode::SUCCESS);
            }
            match (cmd.as_str(), opts) {
                ("stop", []) => {
                    request(&vm, "commit", name, "Committed ")?;
                }
                ("suspend", []) => {
                    ensure!(!vm.ephemeral, "temporary workers cannot suspend");
                    request(&vm, "suspend", name, "Suspended ")?;
                }
                ("save" | "stop", [save]) => {
                    valid(save)?;
                    request(&vm, cmd, save, "Saved ")?;
                }
                _ => bail!("{HELP}"),
            }
        }
        _ => bail!("{HELP}"),
    }
    Ok(ExitCode::SUCCESS)
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;
    use std::os::unix::fs::{FileExt, MetadataExt};

    #[test]
    fn memory_copy_keeps_holes_and_private_branches_share_the_source() -> Result<()> {
        let src = tempfile::tempdir()?;
        let dst = tempfile::tempdir()?;
        let private = tempfile::tempdir()?;
        for file in portable::FILES {
            fs::write(src.path().join(file), file)?;
        }
        let ram = fs::File::create_new(src.path().join("memory"))?;
        ram.set_len(17 << 20)?;
        ram.write_all_at(b"data", (16 << 20) - 2)?;
        let mut live = Live {
            ephemeral: true,
            balloon: true,
            ..Live::default()
        };
        copy_machine(src.path(), dst.path(), live.private_memory())?;
        live.balloon = false;
        copy_machine(src.path(), private.path(), live.private_memory())?;
        let copy = fs::File::open(dst.path().join("memory"))?;
        let mut bytes = [0; 6];
        copy.read_exact_at(&mut bytes, (16 << 20) - 3)?;
        assert_eq!(&bytes, b"\0data\0");
        assert_eq!(copy.metadata()?.len(), 17 << 20);
        assert!(copy.metadata()?.blocks() * 512 < 1 << 20);
        assert_ne!(ram.metadata()?.ino(), copy.metadata()?.ino());
        assert_eq!(
            ram.metadata()?.ino(),
            fs::metadata(private.path().join("memory"))?.ino()
        );
        Ok(())
    }
}
