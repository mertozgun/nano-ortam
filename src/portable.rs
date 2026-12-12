use super::*;
use crate::disk::{self, Backend, Disk, Manifest};
use serde::{Deserialize, Serialize};
use std::io::Read;

const LIMIT: u64 = 128 << 20;
pub(crate) const FILES: [&str; 4] = ["client", "known", "seed.iso", "devices"];

#[derive(Serialize, Deserialize)]
pub struct Image {
    version: u8,
    pub config: (u32, u32, bool),
    machine: String,
    disk: String,
    memory: Manifest,
    files: [String; 4],
}

pub fn machine() -> Result<String> {
    let out = clean(Command::new(format!("qemu-system-{}", env::consts::ARCH)).arg("--version"))
        .output()?;
    ensure!(out.status.success(), "cannot identify QEMU");
    #[cfg(target_os = "linux")]
    let cpu = if Path::new("/dev/kvm").exists() {
        fs::read_to_string("/proc/cpuinfo")?
            .lines()
            .take_while(|l| !l.is_empty())
            .filter(|l| {
                l.starts_with("model name")
                    || l.starts_with("flags")
                    || l.starts_with("Features")
                    || l.starts_with("CPU part")
            })
            .collect::<Vec<_>>()
            .join("\n")
    } else {
        "tcg".into()
    };
    #[cfg(target_os = "macos")]
    let cpu = String::from_utf8(
        clean(Command::new("sysctl").args(["-n", "machdep.cpu.brand_string"]))
            .output()?
            .stdout,
    )?;
    ensure!(!cpu.is_empty(), "cannot identify CPU");
    Ok(format!(
        "{}:{}:{}:{}",
        env::consts::OS,
        env::consts::ARCH,
        cpu,
        String::from_utf8(out.stdout)?
    ))
}

impl Image {
    pub fn open(backend: &Backend, home: &Path, name: &str) -> Result<Self> {
        backend
            .store
            .absent(&format!("claims/{name}"))
            .context("snapshot consumed or claim unavailable")?;
        let key = format!("ram/{name}");
        let data = backend
            .store
            .get(&key)
            .or_else(|e| {
                let disk = backend.store.get(&format!("saves/{name}"))?;
                backend
                    .store
                    .pending(home)
                    .get(&format!("pending/{}-{name}", disk::hash(&disk)))
                    .map_err(|_| e)
            })
            .context("no usable portable snapshot")?;
        let image: Self = serde_json::from_slice(&data)?;
        ensure!(
            image.version == 1 && image.machine == machine()?,
            "incompatible snapshot, QEMU or CPU"
        );
        Ok(image)
    }
    pub fn stage(self, backend: &Backend, dir: &Path, disk: &Disk) -> Result<Memory> {
        ensure!(self.disk == disk.fingerprint()?, "disk checkpoint mismatch");
        for (file, key) in FILES.into_iter().zip(self.files) {
            let data = backend.store.get(&key)?;
            let mut out = fs::File::create(dir.join(file))?;
            out.set_permissions(fs::Permissions::from_mode(0o600))?;
            let len = std::io::copy(
                &mut zstd::stream::read::Decoder::new(data.as_slice())?.take(LIMIT + 1),
                &mut out,
            )?;
            ensure!(len <= LIMIT, "oversized {file}");
        }
        let ram = Disk::mapped(backend.clone(), self.memory, dir, disk::Load::Memory)?;
        ensure!(
            ram.size() == u64::from(self.config.0) << 20,
            "wrong RAM size"
        );
        Memory::open(dir, ram)
    }
    pub fn prepare(
        backend: &Backend,
        dir: &Path,
        live: &Live,
        internet: bool,
        mapped: Option<&mut Memory>,
        machine: &str,
    ) -> Result<Self> {
        let memory = match mapped {
            Some(m) => m.snapshot(dir, backend)?,
            None => backend.image(&fs::File::open(dir.join("memory"))?)?,
        };
        let files = FILES.map(|_| format!("pages/{}", disk::id()));
        for (file, key) in FILES.into_iter().zip(&files) {
            let input = fs::File::open(dir.join(file))?;
            ensure!(input.metadata()?.len() <= LIMIT, "oversized {file}");
            let data = zstd::stream::encode_all(input, 1)?;
            backend.store.put(key, &data)?;
        }
        Ok(Self {
            version: 1,
            config: (live.memory, live.cpus, internet),
            machine: machine.into(),
            disk: String::new(),
            memory,
            files,
        })
    }
    pub fn publish(
        mut self,
        backend: &Backend,
        disk: &Disk,
        home: &Path,
        name: &str,
    ) -> Result<()> {
        self.disk = disk.fingerprint()?;
        let key = format!("ram/{name}");
        let data = serde_json::to_vec(&self)?;
        if let Err(e) = backend.store.put(&key, &data) {
            backend
                .store
                .pending(home)
                .put(&format!("pending/{}-{name}", self.disk), &data)
                .with_context(|| {
                    format!("remote publication failed ({e}), local recovery record failed")
                })?;
            return Err(e).context("retry resume on this runner with the same store");
        }
        Ok(())
    }
}

#[cfg(target_os = "macos")]
pub struct Memory;
#[cfg(target_os = "macos")]
impl Memory {
    fn open(dir: &Path, ram: Disk) -> Result<Self> {
        ram.materialize(&fs::File::create(dir.join("memory"))?)?;
        Ok(Self)
    }
    fn snapshot(&mut self, dir: &Path, backend: &Backend) -> Result<Manifest> {
        backend.image(&fs::File::open(dir.join("memory"))?)
    }
    pub fn ready(&self) {}
    pub fn check(&self) -> Result<()> {
        Ok(())
    }
}

#[cfg(target_os = "linux")]
pub struct Memory {
    disk: Disk,
    mount: std::path::PathBuf,
    child: Child,
}
#[cfg(target_os = "linux")]
impl Memory {
    fn open(dir: &Path, disk: Disk) -> Result<Self> {
        let mount = dir.join("pages");
        fs::create_dir(&mount)?;
        let socket = std::os::unix::net::UnixListener::bind(dir.join("ram.sock"))?;
        let device = disk.clone();
        std::thread::spawn(move || nbd::serve(socket, device.size(), device));
        let child = clean(
            Command::new("setpriv")
                .current_dir(dir)
                .args([
                    "--pdeathsig",
                    "TERM",
                    "nbdfuse",
                    "-C",
                    "1",
                    "-o",
                    "kernel_cache",
                    "pages/memory",
                    "--unix",
                    "ram.sock",
                ])
                .stdout(Stdio::null()),
        )
        .spawn()?;
        let mut memory = Self { disk, mount, child };
        let started = Instant::now();
        while !memory.mount.join("memory").exists() {
            ensure!(
                memory.child.try_wait()?.is_none() && started.elapsed() < Duration::from_secs(8),
                "RAM mount failed, check nbdfuse and /dev/fuse"
            );
            sleep(Duration::from_millis(10));
        }
        std::os::unix::fs::symlink("pages/memory", dir.join("memory"))?;
        Ok(memory)
    }
    fn snapshot(&mut self, dir: &Path, _backend: &Backend) -> Result<Manifest> {
        fs::File::options()
            .read(true)
            .write(true)
            .open(dir.join("memory"))?
            .sync_all()?;
        self.disk.snapshot(dir)
    }
    pub fn ready(&self) {
        self.disk.ready()
    }
    pub fn check(&self) -> Result<()> {
        self.disk.check().context("RAM fault")
    }
}
#[cfg(target_os = "linux")]
impl Drop for Memory {
    fn drop(&mut self) {
        let _ = clean(Command::new("fusermount3").arg("-uz").arg(&self.mount)).status();
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
