use super::*;
use crate::disk::{self, Backend, Disk, Manifest};
use rayon::prelude::*;
use serde::{Deserialize, Serialize};
use std::io::Read;

const LIMIT: u64 = 128 << 20;
pub(crate) const FILES: [&str; 4] = ["client", "known", "seed.iso", "devices"];

#[derive(Clone, Serialize, Deserialize)]
pub struct Image {
    version: u8,
    pub balloon: bool,
    pub session: Option<String>,
    pub machine: String,
    pub memory: Manifest,
    pub files: [String; 4],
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
    use sha2::{Digest, Sha256};
    Ok(hex::encode(Sha256::digest(format!(
        "{}:{}:{}:{}",
        env::consts::OS,
        env::consts::ARCH,
        cpu,
        String::from_utf8(out.stdout)?
    ))))
}

impl Image {
    pub fn stage(self, backend: &Backend, dir: &Path, memory: u32) -> Result<Memory> {
        ensure!(
            self.version == 1 && self.machine == machine()?,
            "incompatible QEMU or CPU, choose a matching runner or use up --recover for disk only"
        );
        FILES
            .into_par_iter()
            .zip(self.files)
            .try_for_each(|(file, key)| -> Result<()> {
                let data = backend.store.get(&key)?;
                let mut out = fs::File::create(dir.join(file))?;
                out.set_permissions(fs::Permissions::from_mode(0o600))?;
                let len = std::io::copy(
                    &mut zstd::stream::read::Decoder::new(data.as_slice())?.take(LIMIT + 1),
                    &mut out,
                )?;
                ensure!(len <= LIMIT, "oversized {file}");
                Ok(())
            })?;
        let ram = Disk::mapped(backend.clone(), self.memory, dir, disk::Load::Memory)?;
        ensure!(ram.size() == u64::from(memory) << 20, "wrong RAM size");
        Memory::open(dir, ram)
    }
    pub fn capture(dir: &Path, mapped: Option<&Memory>, restart: bool) -> Result<disk::Frame> {
        #[cfg(target_os = "linux")]
        if let Some(m) = mapped {
            fs::File::options()
                .read(true)
                .write(true)
                .open(dir.join("memory"))?
                .sync_all()?;
            return m.disk.frozen(dir);
        }
        let path = dir.join("memory");
        #[cfg(target_os = "macos")]
        {
            let _ = mapped;
            if restart {
                let copy = dir.join("paused");
                fs::copy(path, &copy)?;
                let file = fs::File::open(&copy)?;
                fs::remove_file(copy)?;
                return disk::Frame::raw(file);
            }
        }
        let ram = disk::Frame::raw(fs::File::open(path)?)?;
        #[cfg(target_os = "linux")]
        if restart {
            return ram.freeze(dir);
        }
        Ok(ram)
    }
    pub fn prepare(
        backend: &Backend,
        dir: &Path,
        live: &Live,
        frame: disk::Frame,
        machine: &str,
    ) -> Result<Self> {
        let memory = frame.store(backend)?;
        let files = FILES.map(|_| format!("pages/{}", disk::id()));
        FILES
            .into_par_iter()
            .zip(&files)
            .try_for_each(|(file, key)| -> Result<()> {
                let input = fs::File::open(dir.join(file))?;
                ensure!(input.metadata()?.len() <= LIMIT, "oversized {file}");
                let data = zstd::stream::encode_all(input, 1)?;
                backend.store.put(key, &data)
            })?;
        Ok(Self {
            version: 1,
            balloon: live.balloon,
            session: Some(live.session.clone()),
            machine: machine.into(),
            memory,
            files,
        })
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
