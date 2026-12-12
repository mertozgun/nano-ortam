use crate::{nbd::Device, store::Store};
use aes_gcm::aead::{OsRng, rand_core::RngCore};
use anyhow::{Context, Result, ensure};
use rayon::prelude::*;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeSet,
    fs::{self, File},
    io::Write,
    os::unix::fs::FileExt,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex, OnceLock,
        atomic::{AtomicU64, Ordering},
    },
};

const BLOCK: usize = 2 << 20;
const MAX_BLOCKS: usize = 65536;

pub fn id() -> String {
    let mut bytes = [0; 16];
    OsRng.fill_bytes(&mut bytes);
    hex::encode(bytes)
}

#[derive(Clone, Serialize, Deserialize)]
struct Block {
    id: String,
    hash: String,
}

#[derive(Clone, Serialize, Deserialize)]
struct Manifest {
    version: u8,
    arch: String,
    blocks: Vec<Option<Block>>,
    hot: Vec<usize>,
}

fn hash(data: &[u8]) -> String {
    hex::encode(Sha256::digest(data))
}

#[derive(Clone)]
pub struct Backend {
    pub store: Store,
    cache: PathBuf,
    fetched: Arc<AtomicU64>,
}
impl Backend {
    pub fn new(home: &Path) -> Result<Self> {
        let cache = home.join("cache");
        fs::create_dir_all(&cache)?;
        Ok(Self {
            store: Store::open()?,
            cache,
            fetched: Arc::default(),
        })
    }
    pub fn bytes(&self) -> u64 {
        self.fetched.load(Ordering::Relaxed)
    }
    fn cache(&self, hash: &str, data: &[u8]) -> Result<()> {
        let mut tmp = tempfile::NamedTempFile::new_in(&self.cache)?;
        tmp.write_all(data)?;
        tmp.persist(self.cache.join(hash))?;
        Ok(())
    }
    fn fetch(&self, block: &Block) -> Result<Vec<u8>> {
        let path = self.cache.join(&block.hash);
        let bytes = match fs::read(path) {
            Ok(data) if hash(&data) == block.hash => data,
            _ => {
                let data = self.store.get(&format!("blocks/{}", block.id))?;
                self.fetched.fetch_add(data.len() as u64, Ordering::Relaxed);
                ensure!(hash(&data) == block.hash, "wrong block contents");
                let _ = self.cache(&block.hash, &data);
                data
            }
        };
        let data = zstd::bulk::decompress(&bytes, BLOCK)?;
        ensure!(data.len() == BLOCK, "short disk block");
        Ok(data)
    }
    fn upload(&self, file: &File, i: usize) -> Result<Option<Block>> {
        let mut data = vec![0; BLOCK];
        file.read_exact_at(&mut data, (i * BLOCK) as u64)?;
        if data.iter().all(|&b| b == 0) {
            return Ok(None);
        }
        let data = zstd::bulk::compress(&data, 1)?;
        let block = Block {
            id: id(),
            hash: hash(&data),
        };
        self.store.put(&format!("blocks/{}", block.id), &data)?;
        let _ = self.cache(&block.hash, &data);
        Ok(Some(block))
    }
    fn publish(&self, name: &str, m: &Manifest) -> Result<()> {
        self.store
            .put(&format!("saves/{name}"), &serde_json::to_vec(m)?)
    }
    pub fn import(&self, name: &str, file: &File) -> Result<()> {
        let len = file.metadata()?.len() as usize;
        ensure!(
            len > 0 && len.is_multiple_of(BLOCK) && len / BLOCK <= MAX_BLOCKS,
            "expected a disk aligned to 2 MiB, at most 128 GiB"
        );
        let blocks = (0..len / BLOCK)
            .into_par_iter()
            .map(|i| self.upload(file, i))
            .collect::<Result<Vec<_>>>()?;
        self.publish(
            name,
            &Manifest {
                version: 1,
                arch: std::env::consts::ARCH.into(),
                blocks,
                hot: vec![],
            },
        )
    }
}

struct Working {
    file: File,
    base: Vec<Option<Block>>,
    loaded: Vec<OnceLock<Result<(), String>>>,
    backend: Backend,
}
impl Working {
    fn load(&self, i: usize) -> Result<()> {
        let result = self.loaded[i].get_or_init(|| {
            let Some(b) = &self.base[i] else {
                return Ok(());
            };
            self.backend
                .fetch(b)
                .and_then(|bytes| Ok(self.file.write_all_at(&bytes, (i * BLOCK) as u64)?))
                .map_err(|e| format!("{e:#}"))
        });
        result.clone().map_err(anyhow::Error::msg)
    }
}
#[derive(Default)]
struct State {
    dirty: BTreeSet<usize>,
    hot: BTreeSet<usize>,
    ready: bool,
}
#[derive(Clone)]
pub struct Disk {
    work: Arc<Working>,
    state: Arc<Mutex<State>>,
    saved: Arc<Mutex<Manifest>>,
}
impl Disk {
    pub fn open(backend: Backend, name: &str, dir: &Path) -> Result<Self> {
        let m: Manifest = serde_json::from_slice(&backend.store.get(&format!("saves/{name}"))?)?;
        ensure!(
            m.version == 1 && m.arch == std::env::consts::ARCH,
            "incompatible checkpoint"
        );
        let n = m.blocks.len();
        ensure!(
            (1..=MAX_BLOCKS).contains(&n) && m.hot.iter().all(|&i| i < n),
            "invalid disk map"
        );
        for b in m.blocks.iter().flatten() {
            ensure!(
                b.hash.len() == 64
                    && b.id.len() == 32
                    && b.hash
                        .bytes()
                        .chain(b.id.bytes())
                        .all(|v| v.is_ascii_hexdigit()),
                "invalid block ID"
            );
        }
        let file = tempfile::tempfile_in(dir)?;
        file.set_len((n * BLOCK) as u64)?;
        let work = Arc::new(Working {
            file,
            base: m.blocks.clone(),
            loaded: (0..n).map(|_| OnceLock::new()).collect(),
            backend,
        });
        let warm = work.clone();
        let hot = m.hot.clone();
        rayon::spawn(move || {
            hot.into_par_iter().for_each(|i| {
                let _ = warm.load(i);
            })
        });
        Ok(Self {
            work,
            state: Arc::default(),
            saved: Arc::new(Mutex::new(m)),
        })
    }
    pub fn size(&self) -> u64 {
        (self.work.base.len() * BLOCK) as u64
    }
    pub fn ready(&self) {
        self.state.lock().unwrap().ready = true;
    }
    pub fn save(&self, name: &str, dir: &Path) -> Result<usize> {
        let mut saved = self.saved.lock().unwrap();
        let copy = tempfile::tempfile_in(dir)?;
        let mut next = saved.clone();
        let dirty = {
            let mut state = self.state.lock().unwrap();
            let mut data = vec![0; BLOCK];
            for &i in &state.dirty {
                let pos = (i * BLOCK) as u64;
                self.work.file.read_exact_at(&mut data, pos)?;
                copy.write_all_at(&data, pos)?;
            }
            next.hot = state.hot.iter().copied().collect();
            std::mem::take(&mut state.dirty)
        };
        let backend = &self.work.backend;
        let mut publish = || -> Result<()> {
            let updates = dirty
                .par_iter()
                .map(|&i| Ok((i, backend.upload(&copy, i)?)))
                .collect::<Result<Vec<_>>>()?;
            for (i, b) in updates {
                next.blocks[i] = b;
            }
            backend.publish(name, &next)
        };
        match publish() {
            Ok(()) => {
                *saved = next;
                Ok(dirty.len())
            }
            Err(e) => {
                self.state.lock().unwrap().dirty.extend(dirty);
                Err(e)
            }
        }
    }
    fn transfer(
        &self,
        offset: u64,
        len: usize,
        write: bool,
    ) -> Result<std::sync::MutexGuard<'_, State>> {
        if len == 0 {
            return Ok(self.state.lock().unwrap());
        }
        let low = offset as usize / BLOCK;
        let high = (offset as usize + len - 1) / BLOCK;
        for i in low..=high {
            self.work
                .load(i)
                .with_context(|| format!("loading block {i}"))?;
        }
        let mut state = self.state.lock().unwrap();
        if !state.ready {
            state.hot.extend(low..=high);
        }
        if write {
            state.dirty.extend(low..=high);
        }
        Ok(state)
    }
}
impl Device for Disk {
    fn read(&mut self, offset: u64, buf: &mut [u8]) -> Result<()> {
        let _guard = self.transfer(offset, buf.len(), false)?;
        Ok(self.work.file.read_exact_at(buf, offset)?)
    }
    fn write(&mut self, offset: u64, buf: &[u8]) -> Result<()> {
        let _guard = self.transfer(offset, buf.len(), true)?;
        Ok(self.work.file.write_all_at(buf, offset)?)
    }
    fn flush(&mut self) -> Result<()> {
        Ok(self.work.file.sync_data()?)
    }
}
