mod disk;
mod fleet;
mod nbd;
mod portable;
mod resume;
mod session;
mod store;
use session::Live;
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

fn seed(dir: &Path) -> Result<()> {
    fs::create_dir(dir.join("seed"))?;
    for name in ["client", "host"] {
        checked(
            Command::new("ssh-keygen")
                .current_dir(dir)
                .args(["-q", "-t", "ed25519", "-C", "ortam", "-N", "", "-f", name]),
        )?;
    }
    let read = |name: &str| fs::read_to_string(dir.join(name));
    let client = read("client.pub")?;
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
  - echo {} > /run/ortam-id
  - touch /run/ortam-ready
",
            read("host")?.trim().replace('\n', "\n    "),
            host.trim(),
            client.trim(),
            disk::id()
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
    guest_ssh(dir, port, false)
}
fn guest_ssh(dir: &Path, port: &str, tty: bool) -> Command {
    let mut c = Command::new("ssh");
    if tty {
        c.arg("-t");
    }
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
fn ready(dir: &Path, port: &str, reset_clock: bool) -> Result<bool> {
    if !reset_clock {
        return probe_login(dir, port, "test -e /run/ortam-ready");
    }
    if !probe_login(
        dir,
        port,
        "test -e /run/ortam-ready && sudo -n date -u >/dev/null",
    )? {
        return Ok(false);
    }
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)?;
    probe_login(
        dir,
        port,
        &format!("sudo -n date -u -s @{} >/dev/null", now.as_secs_f64()),
    )
}
fn probe_login(dir: &Path, port: &str, command: &str) -> Result<bool> {
    let probe = ssh(dir, port)
        .arg(command)
        .stdout(Stdio::null())
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .spawn()?;
    confirmed(ChildGuard(probe), Instant::now() + Duration::from_secs(10))
}

fn confirmed(mut child: ChildGuard, deadline: Instant) -> Result<bool> {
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

fn launch(
    dir: &Path,
    live: &mut Live,
    internet: bool,
    network_disk: bool,
    boot: Option<&Path>,
    source: Option<resume::Source<'_>>,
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
        if Path::new("/dev/kvm").exists() {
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
    if let Some(dir) = boot {
        let dir = fs::canonicalize(dir)?;
        qemu.arg("-kernel")
            .arg(dir.join("vmlinuz"))
            .arg("-initrd")
            .arg(dir.join("initrd.img"))
            .args(["-append", "root=/dev/vda1 ro"]);
    } else {
        #[cfg(target_arch = "aarch64")]
        qemu.args(["-bios", "edk2-aarch64-code.fd"]);
    }
    let branch = matches!(source, Some(resume::Source::Branch));
    if live.resumable || branch {
        let mapping = if live.ephemeral {
            "share=off,readonly=on,rom=off"
        } else {
            "share=on"
        };
        qemu.args([
            "-object",
            &format!(
                "memory-backend-file,id=mem,size={}M,mem-path=memory,{mapping}",
                live.memory
            ),
            "-machine",
            "memory-backend=mem",
            "-qmp",
            "unix:qmp,server=on,wait=off",
        ]);
        if source.is_some() {
            qemu.args(["-incoming", "defer", "-S"]);
        }
    } else if accel == "kvm" {
        qemu.args(["-device", "virtio-balloon-pci,free-page-reporting=on"]);
    }
    live.port = port.clone();
    let restrict = if internet { "off" } else { "on" };
    let disk = if network_disk {
        "file=nbd+unix:///?socket=disk.sock,format=raw,if=virtio,cache=writeback"
    } else {
        "file=disk,format=qcow2,if=virtio"
    };
    let mut vm = ChildGuard(
        clean(&mut qemu)
            .current_dir(dir)
            .args([
                "-accel",
                accel,
                "-cpu",
                cpu,
                "-m",
                &live.memory.to_string(),
                "-smp",
                &live.cpus.to_string(),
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
                disk,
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
    let resuming = source.is_some();
    if let Some(source) = source {
        resume::restore(dir, source)?;
    }
    let deadline = Instant::now() + Duration::from_secs(if accel == "tcg" { 420 } else { 120 });
    loop {
        ensure!(vm.0.try_wait()?.is_none(), "VM exited before login");
        match ready(dir, &port, resuming) {
            Ok(true) => {
                live.state = "running".into();
                break;
            }
            Ok(false) if Instant::now() <= deadline => {}
            _ if resuming && !branch => {
                live.state = "unconfirmed".into();
                break;
            }
            Err(e) => return Err(e),
            Ok(false) => bail!("guest login timed out"),
        }
        sleep(Duration::from_millis(100));
    }
    if branch {
        initialize_branch(dir, &port, deadline).context("initializing fork identity")?;
    }
    Ok(vm)
}

fn initialize_branch(dir: &Path, port: &str, deadline: Instant) -> Result<()> {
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
        disk::id()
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
        confirmed(child, deadline)?,
        "guest did not confirm reseed, check Python 3 and Linux RNG support"
    );
    Ok(())
}

fn shutdown(dir: &Path, live: &Live, vm: &mut ChildGuard) -> Result<()> {
    checked(ssh(dir,&live.port).arg("sync && sudo -n systemd-run --quiet --on-active=250ms --timer-property=AccuracySec=100ms systemctl poweroff").stdin(Stdio::null())).context("guest did not confirm sync and shutdown request")?;
    let deadline = Instant::now() + Duration::from_secs(300);
    loop {
        if let Some(status) = vm.0.try_wait()? {
            ensure!(status.success(), "VM failed");
            return Ok(());
        }
        ensure!(Instant::now() < deadline, "shutdown timed out");
        sleep(Duration::from_millis(100));
    }
}

fn run(dir: &Path, args: &[String]) -> Result<ExitCode> {
    let mut live = Live::new();
    let mut vm = launch(dir, &mut live, false, false, None, None)?;
    let _ = writeln!(std::io::stderr(), "Ready");
    let mut cmd = ssh(dir, &live.port);
    if !args.is_empty() {
        cmd.arg(fleet::shell_words(args));
    }
    let code = cmd.status()?.code().context("interrupted")?;
    ensure!(code != 255, "SSH failed or command exited 255");
    shutdown(dir, &live, &mut vm)?;
    Ok(ExitCode::from(code as u8))
}
fn main() -> Result<ExitCode> {
    let argv: Vec<_> = env::args().skip(1).collect();
    if let Some(code) = fleet::route(&argv)? {
        return Ok(code);
    }
    if let Some(code) = session::dispatch(&argv)? {
        return Ok(code);
    }
    let usage = "usage: ortam BASE NEW [-- COMMAND ...]\nRun a command or shell on a copy of BASE. Save as NEW in ORTAM_STORE (default .).";
    if matches!(argv.as_slice(), [flag] if flag=="--help" || flag=="-h") {
        println!("{usage}\n{}", session::HELP);
        return Ok(ExitCode::SUCCESS);
    }
    let [base, new, args @ ..] = argv.as_slice() else {
        bail!(usage)
    };
    let args = match args {
        [] => args,
        [sep, _, ..] if sep == "--" => &args[1..],
        _ => bail!(usage),
    };
    ensure!(
        !args.is_empty() || std::io::stdin().is_terminal(),
        "supply -- COMMAND or use an interactive terminal"
    );
    let store = fs::canonicalize(env::var_os("ORTAM_STORE").unwrap_or_else(|| ".".into()))
        .context("opening ORTAM_STORE")?;
    for name in [base, new] {
        ensure!(
            !name.is_empty() && !name.starts_with('.') && !name.contains('/'),
            "expected a disk name in {}, got {name:?}",
            store.display()
        );
    }
    let input = store.join(base);
    let output = store.join(new);
    ensure!(
        input
            .symlink_metadata()
            .with_context(|| format!("opening {}", input.display()))?
            .is_file(),
        "expected a regular disk file"
    );
    ensure!(!output.try_exists()?, "output exists");
    let tmp = tempfile::Builder::new()
        .prefix("ortam-")
        .permissions(fs::Permissions::from_mode(0o700))
        .tempdir()?;
    let dir = tmp.path();
    checked(
        Command::new("qemu-img")
            .current_dir(dir)
            .args(["create", "-q", "-f", "qcow2", "-F", "qcow2", "-b"])
            .arg(&input)
            .arg("disk"),
    )?;
    seed(dir)?;
    let _ = writeln!(std::io::stderr(), "Booting");
    let result = run(dir, args).and_then(|code| {
        let _ = writeln!(std::io::stderr(), "Saving {new}");
        let mut staged = tempfile::NamedTempFile::new_in(&store)?;
        std::io::copy(&mut fs::File::open(dir.join("disk"))?, staged.as_file_mut())?;
        checked(
            Command::new("qemu-img")
                .args([
                    "rebase",
                    "-u",
                    "-f",
                    "qcow2",
                    "-F",
                    "qcow2",
                    "-b",
                    &format!("./{base}"),
                ])
                .arg(staged.path()),
        )?;
        staged
            .as_file()
            .set_permissions(fs::Permissions::from_mode(0o400))?;
        staged.as_file().sync_all()?;
        fs::hard_link(staged.path(), &output).context("publishing without overwrite")?;
        fs::File::open(&store)?
            .sync_all()
            .context("output linked but store sync failed")?;
        Ok(code)
    });
    match result {
        Ok(code) => {
            let _ = writeln!(std::io::stderr(), "Saved {}", output.display());
            Ok(code)
        }
        Err(e) => Err(e.context(format!("VM files retained in {}", tmp.keep().display()))),
    }
}
