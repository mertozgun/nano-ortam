use super::*;
use crate::{
    disk::{self, Backend, Disk},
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
};
pub const HELP: &str = "ortam up NAME [--from SAVE] [--memory MiB] [--cpus N] [--internet]
ortam exec NAME -- COMMAND ...
ortam read NAME PATH | write NAME PATH < FILE
ortam terminal NAME [-- COMMAND ...] | preview NAME PORT
ortam ps
ortam save NAME SAVE | stop NAME [SAVE]
ortam suspend NAME SAVE [--portable] | resume NAME SAVE
ortam fork NAME [--ephemeral | --from-template] CHILD ...
ortam template NAME
ortam run NAME [--from SAVE] -- COMMAND ...
ortam run --from SAVE -- COMMAND ...
ortam import SAVE IMAGE.qcow2 | saves";

#[derive(Default, Serialize, Deserialize)]
pub struct Live {
    pub memory: u32,
    pub cpus: u32,
    pub port: String,
    pub dir: PathBuf,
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
fn lock(home: &Path, name: &str) -> Result<fs::File> {
    valid(name)?;
    Ok(fs::File::options()
        .create(true)
        .read(true)
        .append(true)
        .open(home.join(format!("{name}.lock")))?)
}
fn current(home: &Path, name: &str) -> Result<Live> {
    let f = lock(home, name)?;
    match f.try_lock_shared() {
        Err(fs::TryLockError::WouldBlock) => {}
        Ok(()) => bail!("{name} is not running"),
        Err(e) => return Err(e.into()),
    }
    Ok(serde_json::from_slice(
        &fs::read(home.join(format!("{name}.live"))).context("runner is starting")?,
    )?)
}
fn start(home: &Path, name: &str, args: &[String]) -> Result<()> {
    valid(name)?;
    let log = home.join(format!("{name}.log"));
    let mut child = Command::new(env::current_exe()?)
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
    pub fn new() -> Self {
        Self {
            cpus: 2,
            memory: 1024,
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
    if !args.is_empty() {
        c.arg(fleet::shell_words(args));
    }
    c
}
enum Run<'a> {
    Disposable(&'a str),
    Environment(&'a str, Option<&'a str>),
}
fn run_once(source: Run<'_>, args: &[String]) -> Result<ExitCode> {
    let home = home()?;
    let tmp = workspace(&home)?;
    let dir = tmp.path();
    let backend = Backend::new(&home)?;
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
    seed(dir)?;
    let mut live = Live::new();
    live.ephemeral = true;
    let mut vm = launch(dir, &mut live, false, None)?;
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

fn stage_local(saved: &Path, dir: &Path, live: &Live, disk: &Disk) -> Result<()> {
    ensure!(
        fs::read_to_string(saved.join("disk"))? == disk.fingerprint()?,
        "disk checkpoint mismatch"
    );
    ensure!(
        fs::metadata(saved.join("memory"))?.len() == u64::from(live.memory) << 20,
        "invalid memory size"
    );
    copy_machine(saved, dir, live.ephemeral)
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
) -> Result<(&'static str, &'a [String])> {
    let (mode, children) = match children {
        [flag, rest @ ..] if flag == "--ephemeral" => ("--private-branch", rest),
        [flag, rest @ ..] if flag == "--from-template" => ("--template-branch", rest),
        _ => ("--branch", children),
    };
    ensure!(!children.is_empty(), "{HELP}");
    for (i, child) in children.iter().enumerate() {
        valid(child)?;
        ensure!(
            child != name && !children[..i].contains(child),
            "expected distinct child names"
        );
    }
    Ok((mode, children))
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
    let (mode, children) = branches(name, children)?;
    for child in children {
        lock(home, child)?
            .try_lock_shared()
            .with_context(|| format!("{child} already in use"))?;
    }
    let captured = if mode == "--template-branch" {
        None
    } else {
        Some(capture(home, name)?)
    };
    let token = match &captured {
        Some((temp, _)) => temp.path().file_name().unwrap().to_str().unwrap(),
        None => name,
    };
    let failures = children
        .par_iter()
        .map(
            |child| match start(home, child, &[mode.into(), token.into()]) {
                Ok(()) => 0,
                Err(e) => {
                    let _ = writeln!(std::io::stderr(), "{child}: {e:#}");
                    1
                }
            },
        )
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
    let branch_base: String;
    let mut base = None;
    let mut live = Live::new();
    let mut internet = false;
    let backend = Backend::new(home)?;
    enum Restore {
        Local(PathBuf, fs::File),
        Branch(PathBuf),
        Shared(Box<portable::Image>),
    }
    let mut source = None;
    let mut opts = args.iter();
    while let Some(opt) = opts.next() {
        match opt.as_str() {
            "--from" => {
                let save = opts.next().context("expected save name")?;
                valid(save)?;
                base = Some(save.as_str());
            }
            "--memory" => live.memory = opts.next().context("expected MiB")?.parse()?,
            "--cpus" => live.cpus = opts.next().context("expected CPU count")?.parse()?,
            "--branch" | "--private-branch" | "--template-branch" if args.len() == 2 => {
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
                (live.memory, live.cpus, branch_base) =
                    serde_json::from_slice(&fs::read(saved.join("config"))?)?;
                base = Some(branch_base.as_str());
                live.ephemeral = opt != "--branch";
                source = Some(Restore::Branch(saved));
                break;
            }
            "--resume" if args.len() == 2 => {
                let checkpoint = opts.next().context("missing checkpoint")?;
                valid(checkpoint)?;
                base = Some(checkpoint.as_str());
                let base = checkpoint;
                let saved = home.join(format!("{base}.sleep"));
                if !saved.try_exists()? {
                    let remote = portable::Image::open(&backend, home, base)?;
                    (live.memory, live.cpus, internet) = remote.config;
                    source = Some(Restore::Shared(Box::new(remote)));
                    continue;
                }
                let claim =
                    fs::File::open(saved.join("config")).context("no local memory snapshot")?;
                claim.try_lock().context("resume already in progress")?;
                (live.memory, live.cpus, internet) = serde_json::from_reader(&claim)?;
                source = Some(Restore::Local(saved, claim));
            }
            "--internet" => internet = true,
            _ => bail!("unknown option {opt}"),
        }
    }
    let head = disk::Head::read(&backend.store, name)?;
    let resuming = matches!(source, Some(Restore::Local(..) | Restore::Shared(_)));
    let origin = if resuming {
        base.context("missing snapshot disk")?.to_owned()
    } else {
        head.base(base)?
    };
    let mut head = (!live.ephemeral).then_some(head);
    let base = origin.as_str();
    ensure!(
        (512..=65536).contains(&live.memory) && (1..=64).contains(&live.cpus),
        "expected 512–65536 MiB and 1–64 CPUs"
    );
    let interval = env::var("ORTAM_AUTOSAVE_SECS")
        .unwrap_or_else(|_| "300".into())
        .parse::<u64>()?;
    let tmp = workspace(home)?;
    let dir = tmp.path();
    live.dir = dir.into();
    let mut checkpoint = base.to_owned();
    let record = |live: &Live| -> Result<()> {
        let mut temp = tempfile::NamedTempFile::new_in(home)?;
        serde_json::to_writer(temp.as_file_mut(), live)?;
        temp.persist(&registry)?;
        Ok(())
    };
    live.state = "starting".into();
    record(&live)?;
    ensure!(
        env::var_os("AWS_SESSION_TOKEN").is_none()
            || !env::var("ORTAM_STORE")?.starts_with("s3://"),
        "live sessions require long-lived S3 credentials"
    );
    let mut disk = Disk::open(backend.clone(), base, home, source.is_some())?;
    if resuming && let Some(key) = head.as_ref().and_then(disk::Head::current) {
        ensure!(
            disk::hash(&backend.store.get(&key)?) == disk.fingerprint()?,
            "{name} has a different disk, resume under a new name"
        );
    }
    let ram = backend.for_memory();
    let (mut memory, snapshot) = match source {
        Some(Restore::Shared(img)) => (
            Some(img.stage(&ram, dir, &disk)?),
            Some(resume::Source::Shared(&backend.store, base)),
        ),
        Some(Restore::Local(saved, lock)) => {
            stage_local(&saved, dir, &live, &disk)?;
            (None, Some(resume::Source::Local(saved, lock)))
        }
        Some(Restore::Branch(saved)) => {
            stage_local(&saved, dir, &live, &disk)?;
            disk.inherit(&saved)?;
            (None, Some(resume::Source::Branch))
        }
        None => {
            seed(dir)?;
            (None, None)
        }
    };
    let io = serve_disk(dir, &disk)?;
    let listener = UnixListener::bind(dir.join("control"))?;
    listener.set_nonblocking(true)?;
    let machine = portable::machine()?;
    let mut vm =
        launch(dir, &mut live, internet, snapshot).with_context(|| format!("starting {name}"))?;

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
    let mut last = Instant::now();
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
            if checkpoint.contains('/') {
                bail!("session failed: {e:#}. Unsaved changes were lost")
            }
            bail!("session failed: {e:#}. Restart from {}", checkpoint)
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
                fs::remove_file(&registry)?;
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
        } else if !live.ephemeral
            && (exited || (!stopped && interval != 0 && last.elapsed().as_secs() >= interval))
        {
            (
                (if stopped { "stop" } else { "save" }).to_owned(),
                name.to_owned(),
            )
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
        let suspend = action == "suspend" || action == "portable";
        let mut prepared = None;
        let automatic = client.is_none() || action == "commit";
        let stop = action == "stop" || action == "commit" || suspend;
        let mut conflict = None;
        let mut freezing = false;
        let mut result = (|| -> Result<usize> {
            disk.check()?;
            if !automatic && stop {
                backend.store.available(&save)?;
            }
            if action == "fork" {
                ensure!(
                    !live.ephemeral && !stopped && !internet && memory.is_none(),
                    "fork needs a local computer without internet"
                );
                let path = home.join(format!(".fork-{save}"));
                fs::write(
                    path.join("config"),
                    serde_json::to_vec(&(live.memory, live.cpus, &checkpoint))?,
                )?;
                fs::write(path.join("disk"), disk.fingerprint()?)?;
                freezing = true;
                return resume::freeze(dir, true, || {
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
                ensure!(
                    memory.is_none() || action == "portable",
                    "this guest uses shared memory blocks, specify --portable or use stop for disk only"
                );
                ensure!(
                    action != "portable" || live.memory.is_multiple_of(2),
                    "portable suspend requires an even MiB count"
                );
                let path = home.join(format!("{save}.sleep"));
                ensure!(!path.try_exists()?, "local snapshot exists");
                checked(ssh(dir, &live.port).arg("sync").stdin(Stdio::null()))?;
                freezing = true;
                return resume::freeze(dir, false, || {
                    if action == "portable" {
                        prepared = Some(portable::Image::prepare(
                            &ram,
                            dir,
                            &live,
                            internet,
                            memory.as_mut(),
                            &machine,
                        )?);
                        return disk.save(&save, home);
                    }
                    fs::write(
                        dir.join("config"),
                        serde_json::to_vec(&(live.memory, live.cpus, internet))?,
                    )?;
                    let n = disk.save(&save, home)?;
                    checkpoint = save.clone();
                    fs::write(dir.join("disk"), disk.fingerprint()?)?;
                    for file in portable::FILES
                        .into_iter()
                        .chain(["config", "memory", "disk"])
                    {
                        fs::File::open(dir.join(file))?.sync_all()?;
                    }
                    fs::File::open(dir)?.sync_all()?;
                    fs::rename(dir, &path)?;
                    Ok(n)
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
            let result = if automatic {
                head.as_mut()
                    .context("missing computer")?
                    .checkpoint(&mut disk, home)
            } else {
                disk.save(&save, home)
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
        let publish = result.is_ok() && action != "fork";
        if publish || client.is_none() {
            last = Instant::now();
        }
        let done = stop && result.is_ok();
        let mut response = match result {
            Ok(_) if action == "fork" => format!("Captured {name}, parent {}", live.state),
            Ok(n) if suspend => match fs::File::open(home).and_then(|f| f.sync_all()) {
                Ok(()) => format!("Suspended {save} ({n} changed blocks)"),
                Err(e) => format!("Error: suspended but local durability unconfirmed: {e}"),
            },
            Ok(n) if automatic => match conflict {
                Some(e) => format!(
                    "Error: saved as {checkpoint}, latest revision of {name} unconfirmed: {e:#}"
                ),
                None => format!("Committed {name} ({n} touched blocks)"),
            },
            Ok(n) => format!("Saved {save} ({n} changed blocks)"),
            Err(e) => format!("Error: {e:#}"),
        };
        let reply = |mut response: String, release: Option<fs::File>| {
            if publish
                && !automatic
                && let Some(h) = &mut head
                && let Err(e) = h.advance(&disk)
            {
                response =
                    format!("Error: {response}. Latest revision of {name} unconfirmed: {e:#}");
            }
            drop(release);
            let _ = writeln!(std::io::stderr(), "{response}");
            if let Some(mut s) = client {
                let _ = writeln!(s, "{response}");
            }
        };
        if done {
            drop(vm);
            if let Some(img) = prepared {
                response = match img.publish(&ram, &disk, home, &save) {
                    Ok(()) => format!("Suspended {save} (portable)"),
                    Err(e) => format!(
                        "Error: VM stopped, disk saved as {save}, RAM publication unconfirmed: {e:#}"
                    ),
                };
            }
            let _ = fs::remove_file(registry);
            reply(response, Some(guard));
            return Ok(());
        }
        reply(response, None);
    }
}
pub fn dispatch(args: &[String]) -> Result<ExitCode> {
    match args {
        [cmd, opts @ ..] if cmd == "run" => {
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
            return Ok(run_once(source, args).unwrap_or_else(|e| {
                let _ = writeln!(std::io::stderr(), "ortam run: {e:#}");
                ExitCode::from(125)
            }));
        }
        [cmd, name, image] if cmd == "import" => {
            valid(name)?;
            let backend = Backend::new(&home()?)?;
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
        [cmd] if cmd == "saves" => {
            for name in Store::open()?.list_saves()? {
                println!("{name}");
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
        [cmd, name, save] if cmd == "resume" => {
            start(&home()?, name, &["--resume".into(), save.clone()])?
        }
        [cmd, name, opts @ ..] if cmd == "up" => {
            ensure!(
                opts.first().is_none_or(|s| !matches!(
                    s.as_str(),
                    "--branch" | "--private-branch" | "--template-branch" | "--resume"
                )),
                "{HELP}"
            );
            start(&home()?, name, opts)?
        }
        [cmd, name, opts @ ..]
            if matches!(cmd.as_str(), "exec" | "terminal" | "__target" | "__connect") =>
        {
            let vm = current(&home()?, name)?;
            ensure!(
                matches!(vm.state.as_str(), "running" | "unconfirmed"),
                "{name} is {}",
                vm.state
            );
            let id = vm.dir.file_name().unwrap().to_string_lossy();
            let tty = cmd == "terminal" && std::io::stdin().is_terminal();
            let mut guest = match (cmd.as_str(), opts) {
                ("__target", []) => {
                    println!("{id}");
                    return Ok(ExitCode::SUCCESS);
                }
                ("__connect", [port, expected]) => {
                    ensure!(&*id == expected, "computer restarted, reopen preview");
                    let port = port.parse::<u16>()?;
                    guest_ssh(&vm.dir, &vm.port, &["-W", &format!("127.0.0.1:{port}")])
                }
                ("terminal", []) => {
                    ensure!(tty, "terminal needs a TTY");
                    guest_command(
                        &vm.dir,
                        &vm.port,
                        &["sh","-c","if command -v tmux >/dev/null; then exec tmux new-session -A -s main; fi; echo 'Temporary shell. Install tmux to reconnect.' >&2; exec bash -l"].map(String::from),
                        true,
                    )
                }
                ("terminal" | "exec", [sep, _, ..]) if sep == "--" => {
                    guest_command(&vm.dir, &vm.port, &opts[1..], tty)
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
            let portable = matches!(opts,[_,flag] if cmd=="suspend" && flag=="--portable");
            let save = match opts {
                [s, _] if portable && !s.starts_with("--") => s.clone(),
                [s] if !s.starts_with("--") => s.clone(),
                [] if cmd == "stop" => {
                    request(&vm, "commit", name, "Committed ")?;
                    return Ok(ExitCode::SUCCESS);
                }
                _ => bail!("{HELP}"),
            };
            valid(&save)?;
            ensure!(
                cmd != "suspend" || !vm.ephemeral,
                "temporary workers cannot suspend"
            );
            let action = if portable { "portable" } else { cmd };
            request(
                &vm,
                action,
                &save,
                if cmd == "suspend" {
                    "Suspended "
                } else {
                    "Saved "
                },
            )?;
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
        copy_machine(src.path(), dst.path(), false)?;
        copy_machine(src.path(), private.path(), true)?;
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
