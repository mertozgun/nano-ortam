use super::*;
use crate::disk::{self, Backend, Manifest};
use rayon::prelude::*;
use serde::{Deserialize, Serialize};
use std::io::Read;

const LIMIT: u64 = 128 << 20;
pub(crate) const FILES: [&str; 4] = ["client", "known", "seed.iso", "devices"];

#[derive(Clone, Serialize, Deserialize)]
pub struct Image {
    version: u8,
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
    pub fn stage(self, backend: &Backend, dir: &Path, memory: u32) -> Result<Manifest> {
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
                Ok(out.sync_data()?)
            })?;
        self.memory.restore(backend, &dir.join("memory"), memory)?;
        Ok(self.memory)
    }

    pub fn capture(dir: &Path, restart: bool) -> Result<disk::Frame> {
        let path = dir.join("memory");
        #[cfg(target_os = "macos")]
        {
            fs::File::open(&path)?.sync_data()?;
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
            return ram.freeze(disk::ram()?);
        }
        Ok(ram)
    }
    pub fn prepare(
        backend: &Backend,
        dir: &Path,
        live: &Live,
        frame: disk::Frame,
        machine: &str,
        last: &mut Option<Manifest>,
    ) -> Result<Self> {
        let memory = frame.remember(backend, last)?;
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
            session: Some(live.session.clone()),
            machine: machine.into(),
            memory,
            files,
        })
    }
}
