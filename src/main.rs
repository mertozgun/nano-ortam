mod access;
mod api;
mod disk;
mod fleet;
mod nbd;
mod portable;
mod resume;
mod session;
mod store;
use session::{Live, Status};
fn clean(cmd: &mut std::process::Command) -> &mut std::process::Command {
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
use anyhow::{Context, Result, bail, ensure};
use std::{
    env, fs,
    io::{IsTerminal, Write},
    net::TcpListener,
    os::unix::fs::PermissionsExt,
    os::unix::process::CommandExt,
    path::Path,
    process::{Child, Command, ExitCode, Stdio},
    thread::sleep,
    time::{Duration, Instant},
};

fn checked(cmd: &mut Command) -> Result<()> {
    let status = clean(cmd)
        .status()
        .with_context(|| format!("starting {:?}", cmd.get_program()))?;
    ensure!(
        status.success(),
        "{:?} returned {status}",
        cmd.get_program()
    );
    Ok(())
}

fn seed(dir: &Path, session: &str) -> Result<()> {
    fs::create_dir(dir.join("seed"))?;
    for name in ["client", "host"] {
        checked(
            Command::new("ssh-keygen")
                .current_dir(dir)
                .args(["-q", "-t", "ed25519", "-C", "ortam", "-N", "", "-f", name]),
        )?;
    }
    fs::rename(dir.join("host"), dir.join("seed/host"))?;
    fs::rename(dir.join("client.pub"), dir.join("seed/client.pub"))?;
    fs::write(dir.join("seed/session"), format!("{session}\n"))?;
    let read = |name: &str| fs::read_to_string(dir.join(name));
    let client = read("seed/client.pub")?;
    let host = read("host.pub")?;
    fs::write(dir.join("known"), format!("ortam {host}"))?;
    fs::write(
        dir.join("seed/meta-data"),
        format!(
            "instance-id: {}\nlocal-hostname: ortam\n",
            dir.file_name().unwrap().to_string_lossy()
        ),
    )?;
    fs::write(
        dir.join("seed/user-data"),
        format!(
            "#cloud-config
ssh_keys:
  ed25519_private: |
    {}
  ed25519_public: {}
write_files:
  - path: /etc/ssh/sshd_config.d/00-ortam.conf
    content: AuthorizedKeysFile /run/ortam.pub
  - path: /run/ortam.pub
    content: {}
runcmd:
  - systemctl reload-or-restart ssh
  - loginctl enable-linger debian
  - echo {} > /run/ortam-id
  - touch /run/ortam-ready
",
            read("seed/host")?.trim().replace('\n', "\n    "),
            host.trim(),
            client.trim(),
            session
        ),
    )?;
    #[cfg(target_os = "macos")]
    checked(
        Command::new("hdiutil")
            .current_dir(dir)
            .args([
                "makehybrid",
                "-o",
                "seed.iso",
                "-iso",
                "-joliet",
                "-default-volume-name",
                "cidata",
                "seed",
            ])
            .stdout(Stdio::null()),
    )?;
    #[cfg(target_os = "linux")]
    checked(Command::new("genisoimage").current_dir(dir).args([
        "-quiet", "-o", "seed.iso", "-V", "cidata", "-J", "-r", "seed",
    ]))?;
    Ok(())
}

struct ChildGuard(Child);
impl Drop for ChildGuard {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn ssh(dir: &Path, port: &str) -> Command {
    guest_ssh(dir, port, &[])
}
fn guest_ssh(dir: &Path, port: &str, options: &[&str]) -> Command {
    let mut c = Command::new("ssh");
    c.args(options);
    c.current_dir(dir).args([
        "-F",
        "/dev/null",
        "-oBatchMode=yes",
        "-oControlMaster=auto",
        "-oControlPersist=60",
        "-oControlPath=./master",
        "-oIdentitiesOnly=yes",
        "-oIdentityAgent=none",
        "-oConnectTimeout=3",
        "-oServerAliveInterval=15",
        "-oHostKeyAlias=ortam",
        "-oStrictHostKeyChecking=yes",
        "-oUserKnownHostsFile=known",
        "-i",
        "client",
        "-p",
        port,
        "debian@127.0.0.1",
    ]);
    clean(&mut c);
    c
}
fn configure_dns(dir: &Path, live: &Live) -> bool {
    let probe = format!(
        r#"systemctl is-active --quiet systemd-resolved; case $? in 0) sudo -n resolvectl default-route "$(cat /sys/class/net/e*/ifindex)" {};; 3|4) :;; *) exit 1;; esac"#,
        live.config.internet
    );
    matches!(probe_login(dir, &live.port, &probe), Ok(true))
}
fn sync_clock(dir: &Path, live: &Live) -> Result<bool> {
    let start = Instant::now();
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)?;
    let command = format!(
        "sudo -n timeout -s KILL 5 date -u -s @{} >/dev/null",
        now.as_secs_f64()
    );
    let done = probe_login(dir, &live.port, &command)?;
    if !done || start.elapsed() < Duration::from_secs(2) {
        return Ok(done);
    }
    let verify = Instant::now();
    let reference = (now + start.elapsed()).as_secs();
    let check = format!(
        r#"n=$(/usr/bin/date +%s) && test "$n" -ge {} && test "$n" -le {}"#,
        reference.saturating_sub(1),
        reference + 1
    );
    Ok(probe_login(dir, &live.port, &check)? && verify.elapsed() < Duration::from_secs(1))
}

fn confirm(dir: &Path, live: &mut Live) {
    if let Status::Checking { clock, dns } = live.state {
        let clock = clock && !matches!(sync_clock(dir, live), Ok(true));
        let dns = dns && !configure_dns(dir, live);
        live.state = if clock || dns {
            Status::Checking { clock, dns }
        } else {
            Status::Running
        };
    }
}

fn probe_login(dir: &Path, port: &str, command: &str) -> Result<bool> {
    let probe = ssh(dir, port)
        .arg(command)
        .stdout(Stdio::null())
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .spawn()?;
    confirmed(
        &mut ChildGuard(probe),
        Instant::now() + Duration::from_secs(10),
    )
}

fn confirmed(child: &mut ChildGuard, deadline: Instant) -> Result<bool> {
    loop {
        if let Some(status) = child.0.try_wait()? {
            return Ok(status.success());
        }
        if Instant::now() >= deadline {
            return Ok(false);
        }
        sleep(Duration::from_millis(5));
    }
}

fn kvm() -> bool {
    cfg!(target_os = "linux") && Path::new("/dev/kvm").exists()
}

fn launch(
    dir: &Path,
    live: &mut Live,
    source: Option<resume::Source>,
    claim: impl FnOnce() -> Result<()>,
) -> Result<ChildGuard> {
    let port = TcpListener::bind("127.0.0.1:0")?
        .local_addr()?
        .port()
        .to_string();
    let system = format!("qemu-system-{}", env::consts::ARCH);
    let (mut qemu, accel, cpu) = if cfg!(target_os = "macos") {
        let mut vm = Command::new(system);
        vm.args(["-run-with", "exit-with-parent=on"]);
        (vm, "hvf", "host")
    } else {
        let mut vm = Command::new("setpriv");
        vm.args(["--pdeathsig", "TERM", &system]);
        if kvm() {
            (vm, "kvm", "host")
        } else {
            let _ = writeln!(
                std::io::stderr(),
                "No /dev/kvm. Using slower software emulation."
            );
            (vm, "tcg", "max")
        }
    };
    #[cfg(target_arch = "aarch64")]
    qemu.args(["-machine", "virt"]);
    #[cfg(target_arch = "aarch64")]
    qemu.args(["-bios", "edk2-aarch64-code.fd"]);
    let resuming = matches!(source, Some(resume::Source::Branch | resume::Source::Wake));
    let branch = matches!(source, Some(resume::Source::Branch));
    if source.is_some() {
        qemu.args([
            "-object",
            &format!(
                "memory-backend-file,id=mem,size={}M,mem-path=memory,share=on",
                live.config.memory
            ),
            "-machine",
            "memory-backend=mem",
            "-qmp",
            "unix:qmp,server=on,wait=off",
        ]);
        qemu.arg("-S");
        if resuming {
            qemu.args(["-incoming", "defer"]);
        }
    }
    if accel == "kvm" {
        qemu.args(["-device", "virtio-balloon-pci,free-page-reporting=on"]);
    }
    live.port = port.clone();
    let restrict = if live.config.internet { "off" } else { "on" };
    let mut vm = ChildGuard(
        clean(&mut qemu)
            .current_dir(dir)
            .args([
                "-accel",
                accel,
                "-cpu",
                cpu,
                "-m",
                &live.config.memory.to_string(),
                "-smp",
                &live.config.cpus.to_string(),
                "-display",
                "none",
                "-device",
                "virtio-rng-pci",
                "-boot",
                "order=c,strict=on",
                "-no-reboot",
                "-serial",
                "file:boot.log",
                "-drive",
                "file=nbd+unix:///?socket=disk.sock,format=raw,if=virtio,cache=writeback",
                "-drive",
                "file=seed.iso,format=raw,if=virtio,readonly=on",
                "-nic",
                &format!(
                    "user,model=virtio-net-pci,restrict={restrict},hostfwd=tcp:127.0.0.1:{port}-:22"
                ),
            ])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .spawn()?,
    );
    if let Some(source) = source {
        resume::start(dir, source, claim)?;
    }
    let deadline = Instant::now() + Duration::from_secs(if accel == "tcg" { 420 } else { 120 });
    loop {
        ensure!(vm.0.try_wait()?.is_none(), "VM exited before login");
        match probe_login(dir, &live.port, "test -e /run/ortam-ready") {
            Ok(true) => {
                live.state = Status::Checking {
                    clock: resuming,
                    dns: true,
                };
                break;
            }
            Ok(false) if Instant::now() <= deadline => {}
            _ if resuming && !branch => {
                live.state = Status::Login;
                break;
            }
            Err(e) => return Err(e),
            Ok(false) => bail!("guest login timed out"),
        }
        sleep(Duration::from_millis(100));
    }
    if branch {
        initialize_branch(dir, &port, deadline, &live.session)
            .context("initializing fork identity")?;
    }
    for _ in 0..2 {
        confirm(dir, live);
    }
    Ok(vm)
}

fn initialize_branch(dir: &Path, port: &str, deadline: Instant, session: &str) -> Result<()> {
    use aes_gcm::aead::{OsRng, rand_core::RngCore};
    let mut seed = [0; 32];
    OsRng
        .try_fill_bytes(&mut seed)
        .map_err(|e| anyhow::anyhow!("host randomness: {e}"))?;
    let init = format!(
        r#"sudo -n python3 -c 'import fcntl, sys
RNDRESEEDCRNG = 0x5207
seed = sys.stdin.buffer.read(32)
with open("/dev/urandom", "wb", buffering=0) as rng:
    if len(seed) != 32 or rng.write(seed) != 32:
        sys.exit("incomplete seed")
    fcntl.ioctl(rng, RNDRESEEDCRNG)
open("/run/ortam-id", "w").write("{}\n")'"#,
        session
    );
    let mut child = ChildGuard(
        ssh(dir, port)
            .arg(init)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .spawn()?,
    );
    child.0.stdin.take().unwrap().write_all(&seed)?;
    ensure!(
        confirmed(&mut child, deadline)?,
        "guest did not confirm reseed, check Python 3 and Linux RNG support"
    );
    Ok(())
}

fn sync_guest(dir: &Path, live: &Live, shutdown: Option<&mut ChildGuard>) -> Result<()> {
    let deadline = Instant::now() + Duration::from_secs(300);
    let command = if shutdown.is_some() {
        "sync && sudo -n systemd-run --quiet --on-active=250ms --timer-property=AccuracySec=100ms systemctl poweroff"
    } else {
        "sync"
    };
    let request = ssh(dir, &live.port)
        .arg(command)
        .stdin(Stdio::null())
        .spawn()?;
    ensure!(
        confirmed(&mut ChildGuard(request), deadline)?,
        "guest did not confirm {command}"
    );
    if let Some(vm) = shutdown {
        ensure!(confirmed(vm, deadline)?, "VM shutdown failed or timed out");
    }
    Ok(())
}

fn main() -> Result<ExitCode> {
    let args: Vec<_> = env::args().skip(1).collect();
    if args.is_empty() || matches!(args.as_slice(), [flag] if flag=="--help" || flag=="-h") {
        writeln!(std::io::stdout(), "{}", session::HELP)?;
        return Ok(ExitCode::SUCCESS);
    }
    if args == ["--version"] {
        writeln!(std::io::stdout(), "ortam {}", env!("CARGO_PKG_VERSION"))?;
        return Ok(ExitCode::SUCCESS);
    }
    match args[0].as_str() {
        "connect" | "disconnect" => return fleet::connect(&args),
        "install" | "import" | "serve" | "pack" | "recover" | "__image" => (),
        _ => fleet::pin(&args)?,
    }
    match args.as_slice() {
        [cmd, rest @ ..] if cmd == "install" => Err(Command::new("bash")
            .arg("-c")
            .arg(include_str!("../install.sh"))
            .arg(env::current_exe()?)
            .args(rest)
            .exec()
            .into()),
        [cmd, rest @ ..] if cmd == "desktop" => Err(Command::new("sh")
            .env("BIN", env::current_exe()?)
            .args(["-c", include_str!("../desktop.sh"), "desktop"])
            .args(rest)
            .exec()
            .into()),
        [cmd] if cmd == "__image" => {
            let store = store::Store::open(&session::home()?, true)?;
            store.confirm_store()?;
            ensure!(store.computers()?.is_empty(), "expected an empty store");
            Err(clean(&mut Command::new("sh"))
                .args(["-c", include_str!("../image.sh")])
                .exec()
                .into())
        }
        [cmd, op] if cmd == "api" => api::local(op),
        [cmd, rest @ ..] if cmd == "serve" => api::serve(rest),
        _ => access::client(&args),
    }
}
