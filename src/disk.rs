use crate::store::Store;
use aes_gcm::aead::{OsRng, rand_core::RngCore};
use anyhow::{Context, Result, ensure};
use rayon::prelude::*;
use serde::{Deserialize, Serialize};

use std::{
    collections::BTreeSet,
    fs::{self, File},
    io::Write,
    os::unix::fs::{FileExt, PermissionsExt},
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex, OnceLock,
        atomic::{AtomicU64, Ordering},
    },
};

const BLOCK: usize = 2 << 20;
const PAGE: usize = 4096;
const MAX_PAGES: usize = 4096;
const MAX_DELTAS: u8 = 128;
const MAX_BLOCKS: usize = 65536;

pub fn id() -> String {
    let mut bytes = [0; 16];
    OsRng.fill_bytes(&mut bytes);
    hex::encode(bytes)
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Manifest {
    version: u8,
    arch: String,
    blocks: Vec<Option<String>>,
    hot: Vec<usize>,
}

impl Manifest {
    fn size(&self) -> Result<u64> {
        ensure!(
            self.version == 2 && self.arch == std::env::consts::ARCH,
            "incompatible checkpoint"
        );
        let n = self.blocks.len();
        ensure!(
            (1..=MAX_BLOCKS).contains(&n) && self.hot.iter().all(|&i| i < n),
            "invalid block map"
        );
        for b in self.blocks.iter().flatten() {
            ensure!(
                b.len() == 64 && b.bytes().all(|v| v.is_ascii_hexdigit()),
                "invalid block ID"
            );
        }
        Ok((n * BLOCK) as u64)
    }

    pub fn restore(&self, backend: &Backend, path: &Path, memory: u32) -> Result<()> {
        let size = self.size()?;
        ensure!(size == u64::from(memory) << 20, "wrong RAM size");
        let file = File::create(path)?;
        file.set_len(size)?;
        self.blocks
            .par_iter()
            .enumerate()
            .try_for_each(|(i, block)| backend.load(&file, i, block))?;
        Ok(file.sync_data()?)
    }
}

#[derive(Clone)]
pub struct Backend {
    pub store: Store,
    cache: Option<PathBuf>,
    fetched: Arc<AtomicU64>,
}
impl Backend {
    pub fn new(home: &Path, import: bool) -> Result<Self> {
        let store = Store::open(home, import)?;
        let cache = store.remote().then(|| home.join("cache"));
        if let Some(dir) = &cache {
            fs::create_dir_all(dir)?;
        }
        Ok(Self {
            store,
            cache,
            fetched: Arc::default(),
        })
    }
    pub fn for_memory(&self) -> Self {
        Self {
            fetched: Arc::default(),
            ..self.clone()
        }
    }
    pub fn bytes(&self) -> u64 {
        self.fetched.load(Ordering::Relaxed)
    }
    fn slot(&self, block: &str) -> Option<PathBuf> {
        self.cache.as_ref().map(|dir| dir.join(&block[..3]))
    }
    fn cache(&self, block: &str, data: &[u8]) {
        if let Some(path) = self.slot(block)
            && let Ok(wire) = self.store.seal(block, data)
        {
            let _ = fs::write(path, wire);
        }
    }
    fn compressed(&self, block: &str) -> Result<Vec<u8>> {
        let slot = self.slot(block);
        let cached = || {
            self.store
                .unseal(block, fs::read(slot.as_ref()?).ok()?)
                .ok()
        };
        if let Some(data) = cached() {
            return Ok(data);
        }
        let lock = slot
            .as_ref()
            .and_then(|path| File::options().create(true).append(true).open(path).ok())
            .filter(|f| f.lock().is_ok());
        if lock.is_some()
            && let Some(data) = cached()
        {
            return Ok(data);
        }
        let data = self.store.get(&format!("blocks/{block}"))?;
        self.fetched.fetch_add(data.len() as u64, Ordering::Relaxed);
        ensure!(self.store.block_id(&data) == block, "wrong block contents");
        self.cache(block, &data);
        Ok(data)
    }
    fn fetch(&self, block: &str) -> Result<Vec<u8>> {
        let bytes = self.compressed(block)?;
        let data = zstd::bulk::decompress(&bytes, BLOCK)?;
        ensure!(data.len() == BLOCK, "short disk block");
        Ok(data)
    }
    fn load(&self, file: &File, i: usize, block: &Option<String>) -> Result<()> {
        if let Some(id) = block {
            populate_empty_range(file, (i * BLOCK) as u64, &self.fetch(id)?)?;
        }
        Ok(())
    }
    fn upload(&self, file: &File, i: usize, known: Option<&str>) -> Result<Option<String>> {
        let mut data = vec![0; BLOCK];
        file.read_exact_at(&mut data, (i * BLOCK) as u64)?;
        if data.iter().all(|&b| b == 0) {
            return Ok(None);
        }
        let data = zstd::bulk::compress(&data, 1)?;
        let block = self.store.block_id(&data);
        if known != Some(&block) {
            self.store.put(&format!("blocks/{block}"), &data)?;
            self.cache(&block, &data);
        }
        Ok(Some(block))
    }
    pub fn provision(&self, source: &str, name: &str, key: &str) -> Result<String> {
        crate::session::valid(name)?;
        crate::session::valid(key)?;
        ensure!(
            crate::session::target(source)?.1.is_some(),
            "pin the source with NAME@ID"
        );
        let request = Origin::Copy {
            source: source.into(),
            key: key.into(),
        };
        let existing = |entry: Entry| {
            ensure!(
                entry.head.origin == request && entry.disk.is_some(),
                "copy request conflicts with an existing or retired computer"
            );
            self.store.confirm_directory(&entry.head.directory)?;
            Ok(entry.head.id)
        };
        let child = Entry::read(&self.store, name)?;
        if child.disk.is_some() || child.head.origin != Origin::Ordinary {
            return existing(child);
        }
        let source = Entry::read(&self.store, source)?;
        ensure!(
            source.state() == Some("stopped"),
            "expected a stopped source"
        );
        let mut head = child.head;
        head.config = source.head.config;
        head.origin = request.clone();
        if let Err(error) = head.publish(self, &source.disk.context("missing source")?) {
            if error.is::<crate::store::Linked>() {
                return Err(error);
            }
            return existing(Entry::read(&self.store, name)?).map_err(|_| error);
        }
        Ok(head.id)
    }
    pub fn copy(&self, name: &str, m: &Manifest, config: Config) -> Result<String> {
        let mut child = Entry::vacant(&self.store, name)?;
        child.config = config;
        child.publish(self, m)?;
        Ok(child.id)
    }
    pub fn import(&self, mut target: Head, file: &File) -> Result<()> {
        target.publish(self, &self.image(file)?)
    }
    pub fn image(&self, file: &File) -> Result<Manifest> {
        Frame::raw(file.try_clone()?)?.store(self)
    }
}

#[cfg(target_os = "linux")]
pub fn ram() -> Result<File> {
    use rustix::fs::{MemfdFlags, memfd_create};
    Ok(memfd_create("ortam-ram", MemfdFlags::CLOEXEC)?.into())
}

pub struct Frame {
    file: File,
    manifest: Manifest,
    changes: Vec<usize>,
}
impl Frame {
    pub fn raw(file: File) -> Result<Self> {
        let len = file.metadata()?.len() as usize;
        ensure!(
            len > 0 && len.is_multiple_of(BLOCK) && len / BLOCK <= MAX_BLOCKS,
            "expected a disk aligned to 2 MiB, at most 128 GiB"
        );
        let count = len / BLOCK;
        let changes = (0..count)
            .filter(|i| {
                use rustix::fs::{SeekFrom, seek};
                match seek(&file, SeekFrom::Data((i * BLOCK) as u64)) {
                    Ok(next) => next < ((i + 1) * BLOCK) as u64,
                    Err(rustix::io::Errno::NXIO) => false,
                    Err(_) => true,
                }
            })
            .collect();
        Ok(Self {
            file,
            changes,
            manifest: Manifest {
                version: 2,
                arch: std::env::consts::ARCH.into(),
                blocks: vec![None; count],
                hot: vec![],
            },
        })
    }

    pub fn freeze(mut self, scratch: File) -> Result<Self> {
        scratch.set_len(self.file.metadata()?.len())?;
        self.changes
            .par_iter()
            .try_for_each_init(Vec::new, |data, &i| {
                copy_block(&self.file, &scratch, i, data)
            })?;
        scratch.sync_data()?;
        self.file = scratch;
        Ok(self)
    }

    pub fn remember(mut self, backend: &Backend, last: &mut Option<Manifest>) -> Result<Manifest> {
        if let Some(previous) = last {
            for &i in &self.changes {
                self.manifest.blocks[i].clone_from(&previous.blocks[i]);
            }
        }
        let image = self.store(backend)?;
        *last = Some(image.clone());
        Ok(image)
    }
    pub fn store(mut self, backend: &Backend) -> Result<Manifest> {
        self.upload(backend)?;
        Ok(self.manifest)
    }

    fn upload(&mut self, backend: &Backend) -> Result<()> {
        let updates = self
            .changes
            .par_iter()
            .map(|&i| {
                let known = self.manifest.blocks[i].as_deref();
                Ok((i, backend.upload(&self.file, i, known)?))
            })
            .collect::<Result<Vec<_>>>()?;
        for (i, block) in updates {
            self.manifest.blocks[i] = block;
        }
        Ok(())
    }
}

struct Working {
    file: File,
    slots: Vec<Mutex<Option<String>>>,
    fault: OnceLock<String>,
    backend: Backend,
}
fn populate_empty_range(file: &File, offset: u64, bytes: &[u8]) -> Result<()> {
    const RUN: usize = 64 * 1024;
    static ZERO: [u8; RUN] = [0; RUN];
    for (i, chunk) in bytes.chunks(RUN).enumerate() {
        if chunk != &ZERO[..chunk.len()] {
            file.write_all_at(chunk, offset + (i * RUN) as u64)?;
        }
    }
    Ok(())
}

fn copy_block(from: &File, to: &File, i: usize, data: &mut Vec<u8>) -> Result<()> {
    data.resize(BLOCK, 0);
    let pos = (i * BLOCK) as u64;
    from.read_exact_at(data, pos)?;
    populate_empty_range(to, pos, data)
}

impl Working {
    fn load(&self, i: usize) -> Result<()> {
        let mut slot = self.slots[i].lock().unwrap();
        if slot.is_some() {
            self.backend.load(&self.file, i, &slot)?;
            *slot = None;
        }
        Ok(())
    }
}
#[derive(Default)]
struct State {
    pending: BTreeSet<usize>,
    dirty: BTreeSet<usize>,
    hot: BTreeSet<usize>,
    ready: bool,
}
#[derive(Clone)]
pub struct Disk {
    pub live: Option<Arc<Mutex<Head>>>,
    work: Arc<Working>,
    state: Arc<Mutex<State>>,
    saved: Arc<Mutex<Manifest>>,
}
#[derive(Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Config {
    pub memory: u32,
    pub cpus: u32,
    pub internet: bool,
}
impl Default for Config {
    fn default() -> Self {
        Self {
            memory: 1024,
            cpus: 2,
            internet: false,
        }
    }
}

#[derive(Clone, Serialize, Deserialize)]
pub enum Phase {
    Stopped,
    Running {
        token: String,
        runner: Option<String>,
    },
    Suspended(Box<crate::portable::Image>),
}

pub type Record = (Manifest, Config, Phase, String);

#[derive(Default, Clone, PartialEq, Serialize, Deserialize)]
enum Origin {
    #[default]
    Ordinary,
    Copy {
        source: String,
        key: String,
    },
    Retired,
}

#[derive(Deserialize)]
struct Stored(Manifest, Config, Phase, String, #[serde(default)] Origin);

pub struct Entry {
    head: Head,
    disk: Option<Manifest>,
}

pub enum Publication {
    Confirmed,
    Unconfirmed(anyhow::Error),
}

pub struct Head {
    pub id: String,
    origin: Origin,
    pub config: Config,
    depth: u8,
    pub phase: Phase,
    directory: String,
    revision: u64,
}
impl Entry {
    fn revision(key: &str) -> Result<u64> {
        let n = key.parse::<u64>().context("invalid revision")?;
        ensure!(
            key == format!("{n:020}") && n < u64::MAX,
            "invalid revision"
        );
        Ok(n)
    }
    pub fn read(store: &Store, key: &str) -> Result<Self> {
        let (name, expected) = crate::session::target(key)?;
        let directory = format!("env-{name}");
        let mut selected = store.first(&directory)?;
        let (revision, bytes) = loop {
            let Some(key) = selected else {
                break (u64::MAX, None);
            };
            match store.get(&format!("{directory}/{key}")) {
                Ok(data) => break (Self::revision(&key)?, Some(data)),
                Err(error)
                    if !store.remote()
                        && error
                            .downcast_ref::<std::io::Error>()
                            .is_some_and(|e| e.kind() == std::io::ErrorKind::NotFound) =>
                {
                    selected = store.first(&directory)?;
                    if selected.as_ref().is_none_or(|next| next >= &key) {
                        return Err(error);
                    }
                }
                Err(error) => return Err(error),
            }
        };
        let mut disk = None;
        let mut head = Head {
            id: id(),
            origin: Origin::Ordinary,
            directory,
            depth: 0,
            revision,
            config: Config::default(),
            phase: Phase::Stopped,
        };
        if bytes.as_deref() == Some(b"retired") {
            head.origin = Origin::Retired;
        } else if let Some(bytes) = bytes.filter(|b| b != b"null") {
            let record: Stored = match bytes.as_slice() {
                [0, n @ 1..=MAX_DELTAS, ..] => {
                    ensure!(
                        revision < u64::MAX - u64::from(*n),
                        "invalid revision chain"
                    );
                    head.depth = *n;
                    let record: Stored = serde_json::from_slice(&store.get(&head.basis())?)?;
                    ensure!(
                        matches!(record.2, Phase::Running { .. }),
                        "unexpected delta"
                    );
                    record
                }
                _ => serde_json::from_slice(&bytes)?,
            };
            head.config = record.1;
            disk = Some(record.0);
            head.phase = record.2;
            head.id = record.3;
            head.origin = record.4;
        }
        ensure!(
            expected.is_none_or(|id| id == head.id),
            "{name} has been replaced"
        );
        Ok(Self { head, disk })
    }
    pub fn vacant(store: &Store, name: &str) -> Result<Head> {
        crate::session::valid(name)?;
        let Self { head, disk } = Self::read(store, name)?;
        ensure!(disk.is_none(), "computer already exists, choose a new name");
        Ok(head)
    }
    pub fn head(&self) -> &Head {
        &self.head
    }
    pub fn state(&self) -> Option<&'static str> {
        self.disk.as_ref().map(|_| match self.head.phase {
            Phase::Running { .. } => "claimed",
            Phase::Stopped => "stopped",
            Phase::Suspended(_) => "suspended",
        })
    }
    pub fn snapshot(self) -> Result<Record> {
        ensure!(
            !matches!(self.head.phase, Phase::Running { .. }),
            "computer claimed, contact the active runner"
        );
        Ok((
            self.disk.context("no such computer")?,
            self.head.config,
            self.head.phase,
            self.head.id,
        ))
    }
    pub fn delete(&self, store: &Store) -> Result<()> {
        match self.disk.as_ref().map(|_| &self.head.phase) {
            None => Ok(()),
            Some(Phase::Running { .. }) => {
                anyhow::bail!("computer claimed, stop it before deleting")
            }
            Some(_) => self.head.tombstone(store),
        }
    }
    pub fn attach(self, backend: &Backend, home: &Path, dir: &Path) -> Result<(Head, Disk, Phase)> {
        let Self { mut head, disk } = self;
        let mut state = std::mem::replace(&mut head.phase, Phase::Stopped);
        let Some(mut manifest) = disk else {
            return Ok((head, Disk::open(backend.clone(), "base", dir)?.0, state));
        };
        if let Phase::Running { token, .. } = state {
            let pending = format!("pending/{token}");
            ensure!(
                home.join(&pending).try_exists()?,
                "computer already claimed; fence the runner before disk recovery"
            );
            Stored(manifest, head.config, state, head.id, head.origin) =
                serde_json::from_slice(&backend.store.local_at(home)?.get(&pending)?)?;
        }
        let load = if matches!(state, Phase::Suspended(_)) {
            Load::Resume
        } else {
            Load::Boot
        };
        Ok((
            head,
            Disk::mapped(backend.clone(), manifest, dir, load)?,
            state,
        ))
    }
    pub fn recover(self, backend: &Backend, home: &Path, key: &str, token: &str) -> Result<()> {
        ensure!(
            self.head.recovery().as_deref() == Some(token),
            "stale recovery token, fence the runner and inspect {key}"
        );
        let (mut head, disk) = self.replay(backend, home)?;
        head.advance(&disk)
    }
    fn replay(self, backend: &Backend, dir: &Path) -> Result<(Head, Disk)> {
        let Self { mut head, disk } = self;
        let store = &backend.store;
        let depth = head.depth;
        head.phase = Phase::Stopped;
        let mut disk = Disk::mapped(
            backend.clone(),
            disk.context("no computer to recover")?,
            dir,
            Load::Resume,
        )?;
        if depth != 0 {
            let history: Vec<_> = (0..depth).rev().collect();
            for batch in history.chunks(8) {
                let records = batch
                    .par_iter()
                    .map(|&back| store.get(&head.key(back)))
                    .collect::<Result<Vec<_>>>()?;
                for (&back, data) in batch.iter().zip(records) {
                    ensure!(data.starts_with(&[0, depth - back]), "broken disk history");
                    let bytes = zstd::bulk::decompress(&data[2..], MAX_PAGES * (PAGE + 4))?;
                    ensure!(
                        !bytes.is_empty() && bytes.len().is_multiple_of(PAGE + 4),
                        "invalid disk delta"
                    );
                    for part in bytes.as_chunks::<{ PAGE + 4 }>().0 {
                        let offset =
                            u64::from(u32::from_be_bytes(part[..4].try_into()?)) * PAGE as u64;
                        ensure!(offset < disk.size(), "invalid page");
                        disk.write(offset, &part[4..])?;
                    }
                }
            }
            disk.stage()?;
        }
        Ok((head, disk))
    }
}
impl Head {
    pub fn claim(&self) -> Option<&str> {
        match &self.phase {
            Phase::Running { token, .. } => Some(token),
            _ => None,
        }
    }
    pub fn recovery(&self) -> Option<String> {
        match &self.phase {
            Phase::Stopped => None,
            Phase::Running { token, .. } => Some(token.clone()),
            Phase::Suspended(_) => Some(format!("{}-{}", self.id, self.number())),
        }
    }
    pub fn runner(&self) -> Option<&str> {
        match &self.phase {
            Phase::Running { runner, .. } => runner.as_deref(),
            _ => None,
        }
    }
    pub fn tombstone(&self, store: &Store) -> Result<()> {
        store.put(
            &self.next()?,
            if self.origin == Origin::Ordinary {
                b"null"
            } else {
                b"retired"
            },
        )?;
        self.retire(store);
        Ok(())
    }
    pub fn number(&self) -> u64 {
        u64::MAX - self.revision
    }
    pub fn current(&self) -> Option<String> {
        (self.revision != u64::MAX).then(|| format!("{}/{:020}", self.directory, self.revision))
    }
    fn next(&self) -> Result<String> {
        let next = self
            .revision
            .checked_sub(1)
            .context("revision limit reached")?;
        Ok(format!("{}/{next:020}", self.directory))
    }
    fn basis(&self) -> String {
        self.key(self.depth)
    }
    fn key(&self, back: u8) -> String {
        format!("{}/{:020}", self.directory, self.revision + u64::from(back))
    }
    fn flush(&mut self, disk: &mut Disk) -> Result<()> {
        if !matches!(self.phase, Phase::Running { .. }) {
            return Ok(());
        }
        let pages = std::mem::take(&mut disk.state.lock().unwrap().pending);
        if pages.is_empty() {
            return Ok(());
        }
        if pages.len() > MAX_PAGES || self.depth == MAX_DELTAS {
            disk.update(|backend, m| self.publish(backend, m))?;
            return Ok(());
        }
        let mut data = vec![0; pages.len() * (PAGE + 4)];
        for (page, part) in pages
            .into_iter()
            .zip(data.as_chunks_mut::<{ PAGE + 4 }>().0)
        {
            part[..4].copy_from_slice(&(page as u32).to_be_bytes());
            disk.work
                .file
                .read_exact_at(&mut part[4..], (page * PAGE) as u64)?;
        }
        let mut record = vec![0, self.depth + 1];
        zstd::stream::copy_encode(data.as_slice(), &mut record, 1)?;
        disk.work.backend.store.put(&self.next()?, &record)?;
        self.revision -= 1;
        self.depth += 1;
        Ok(())
    }
    fn encode(&self, manifest: &Manifest, phase: &Phase) -> Result<Vec<u8>> {
        Ok(if self.origin == Origin::Ordinary {
            serde_json::to_vec(&(manifest, self.config, phase, &self.id))?
        } else {
            serde_json::to_vec(&(manifest, self.config, phase, &self.id, &self.origin))?
        })
    }
    pub fn publish(&mut self, backend: &Backend, manifest: &Manifest) -> Result<()> {
        backend
            .store
            .put(&self.next()?, &self.encode(manifest, &self.phase)?)?;
        self.retire(&backend.store);
        self.revision -= 1;
        self.depth = 0;
        Ok(())
    }
    fn retire(&self, store: &Store) {
        for back in 0..self.depth {
            store.discard_delta(&self.key(back));
        }
    }
    pub fn checkpoint(&mut self, disk: &mut Disk) -> Result<(usize, String, Publication)> {
        let mut target = self.next()?;
        let mut publication = Publication::Confirmed;
        let count = disk.update(|backend, next| {
            if let Err(e) = self.publish(backend, next) {
                target = format!("recovery-{}", id());
                backend
                    .copy(&target, next, self.config)
                    .with_context(|| format!("commit failed ({e:#}) and recovery save failed"))?;
                publication = Publication::Unconfirmed(e);
            }
            Ok(())
        })?;
        Ok((count, target, publication))
    }
    pub fn suspend(
        &self,
        disk: &Disk,
        home: &Path,
        image: crate::portable::Image,
        can_continue: bool,
    ) -> Result<Publication> {
        let Phase::Running { token, .. } = &self.phase else {
            anyhow::bail!("missing claim")
        };
        let next = self.next()?;
        let key = format!("pending/{token}");
        let store = &disk.work.backend.store;
        let data = self.encode(
            &disk.saved.lock().unwrap(),
            &Phase::Suspended(Box::new(image)),
        )?;
        let local = match store
            .local_at(home)
            .and_then(|pending| pending.put(&key, &data))
        {
            Ok(()) => None,
            Err(e) if can_continue && !e.is::<crate::store::Linked>() => {
                return Err(e.context("cannot stage suspension"));
            }
            Err(e) => Some(e),
        };
        if let Err(e) = store.put(&next, &data) {
            return Ok(Publication::Unconfirmed(match local {
                None => e.context("retry up on this runner"),
                Some(error) => e.context(format!("local recovery uncertain: {error:#}")),
            }));
        }
        self.retire(store);
        let _ = fs::remove_file(home.join(key));
        Ok(Publication::Confirmed)
    }
    pub fn advance(&mut self, disk: &Disk) -> Result<()> {
        let backend = &disk.work.backend;
        let local = !backend.store.remote();
        if local {
            self.check_claim(&backend.store)?;
        }
        self.publish(backend, &disk.saved.lock().unwrap())?;
        if local {
            self.check_claim(&backend.store)?;
        }
        Ok(())
    }
    fn check_claim(&self, store: &Store) -> Result<()> {
        let latest = store
            .first(&self.directory)?
            .map(|key| format!("{}/{key}", self.directory));
        ensure!(latest == self.current(), "superseded claim");
        Ok(())
    }
}
fn retained(store: &Store) -> Result<BTreeSet<String>> {
    let mut keys = BTreeSet::new();
    let names = store.computers()?;
    ensure!(
        !names.is_empty(),
        "no computers found, check the source store"
    );
    for name in names {
        let entry = Entry::read(store, &name)?;
        if entry.state().is_none() {
            if entry.head.origin == Origin::Retired {
                keys.insert(entry.head.key(0));
            }
            continue;
        }
        keys.insert(entry.head.key(0));
        let (disk, _, phase, _) = entry
            .snapshot()
            .with_context(|| format!("cannot pack {name}"))?;
        let mut blocks = |m: Manifest| {
            keys.extend(
                m.blocks
                    .into_iter()
                    .flatten()
                    .map(|id| format!("blocks/{id}")),
            )
        };
        blocks(disk);
        if let Phase::Suspended(image) = phase {
            blocks(image.memory);
            keys.extend(image.files);
        }
    }
    Ok(keys)
}

pub fn pack(store: &Store, destination: &Path) -> Result<()> {
    use rustix::fs::{CWD, RenameFlags, renameat_with};
    let path = std::path::absolute(destination)?;
    ensure!(!path.try_exists()?, "choose a new destination");
    let parent = path.parent().context("missing parent directory")?;
    store.check_destination(parent)?;
    let keys = retained(store)?;
    let temp = tempfile::Builder::new()
        .permissions(fs::Permissions::from_mode(0o700))
        .tempdir_in(parent)?;
    let target = store.local_at(temp.path())?;
    target.initialize()?;
    keys.par_iter().try_for_each(|key| {
        let bytes = store.get(key)?;
        if let Some(id) = key.strip_prefix("blocks/") {
            ensure!(store.block_id(&bytes) == id, "invalid block {id}");
        }
        target.put(key, &bytes)
    })?;
    ensure!(retained(store)? == keys, "source changed during pack");
    File::open(temp.path())?.sync_all()?;
    renameat_with(CWD, temp.path(), CWD, &path, RenameFlags::NOREPLACE)?;
    let _ = temp.keep();
    File::open(parent)?
        .sync_all()
        .context("pack published but directory sync failed")?;
    writeln!(std::io::stdout(), "{} objects", keys.len())?;
    Ok(())
}

pub enum Load {
    Boot,
    Resume,
}

impl Disk {
    pub fn open(backend: Backend, name: &str, dir: &Path) -> Result<(Self, Head)> {
        let Entry { head, disk } = Entry::read(&backend.store, name)?;
        ensure!(
            matches!(head.phase, Phase::Stopped),
            "computer active or suspended, use up and exec"
        );
        let manifest = disk.context("no such computer")?;
        Ok((Self::mapped(backend, manifest, dir, Load::Boot)?, head))
    }
    pub fn commit(&mut self, mut head: Head) -> Result<()> {
        let key = head.next()?;
        self.update(|backend, next| head.publish(backend,next))
            .with_context(|| format!("commit of {key} unconfirmed, the command ran and may have committed; do not replay blindly"))?;
        Ok(())
    }
    pub fn mapped(backend: Backend, m: Manifest, dir: &Path, load: Load) -> Result<Self> {
        let file = tempfile::tempfile_in(dir)?;
        file.set_len(m.size()?)?;
        let work = Arc::new(Working {
            file,
            slots: m.blocks.iter().cloned().map(Mutex::new).collect(),
            fault: OnceLock::new(),
            backend,
        });
        let hot = m.hot.clone();
        let mut state = State::default();
        if matches!(load, Load::Resume) {
            state.hot.extend(hot);
            state.ready = true;
        } else if !hot.is_empty() {
            let warm = work.clone();
            rayon::spawn(move || {
                hot.into_par_iter().for_each(|i| {
                    let _ = warm.load(i);
                })
            });
        }
        Ok(Self {
            work,
            live: None,
            state: Arc::new(Mutex::new(state)),
            saved: Arc::new(Mutex::new(m)),
        })
    }
    pub fn size(&self) -> u64 {
        (self.work.slots.len() * BLOCK) as u64
    }
    pub fn ready(&self) {
        self.state.lock().unwrap().ready = true;
    }
    pub fn check(&self) -> Result<()> {
        if let Some(reason) = self.work.fault.get() {
            anyhow::bail!("disk I/O failed: {reason}");
        }
        Ok(())
    }

    #[cfg(test)]
    pub fn save(&mut self, name: &str) -> Result<usize> {
        self.update(|backend, next| backend.copy(name, next, Config::default()).map(drop))
    }
    pub fn stage(&mut self) -> Result<()> {
        self.update(|_, _| Ok(())).map(|_| ())
    }
    #[cfg(test)]
    fn snapshot(&mut self) -> Result<Manifest> {
        self.stage()?;
        Ok(self.saved.lock().unwrap().clone())
    }
    pub fn frozen(&self, dir: &Path) -> Result<Frame> {
        let saved = self.saved.lock().unwrap();
        let state = self.state.lock().unwrap();
        self.frame(&saved, &state)?
            .freeze(tempfile::tempfile_in(dir)?)
    }

    fn frame(&self, saved: &Manifest, state: &State) -> Result<Frame> {
        self.check()?;
        self.work
            .file
            .sync_data()
            .context("syncing disk before capture")
            .inspect_err(|error| self.fault(error))?;
        let mut manifest = saved.clone();
        manifest.hot = state.hot.iter().copied().collect();
        Ok(Frame {
            manifest,
            changes: state.dirty.iter().copied().collect(),
            file: self.work.file.try_clone()?,
        })
    }

    pub fn save_copy(&self, mut child: Head, dir: &Path) -> Result<(usize, String)> {
        let backend = &self.work.backend;
        let mut frame = self.frozen(dir)?;
        frame.upload(backend)?;
        self.check()?;
        {
            let owner = self.live.as_ref().context("missing claim")?.lock().unwrap();
            owner.check_claim(&backend.store)?;
            child.config = owner.config;
        }
        child.publish(backend, &frame.manifest)?;
        Ok((frame.changes.len(), child.id))
    }

    fn update(&mut self, commit: impl FnOnce(&Backend, &Manifest) -> Result<()>) -> Result<usize> {
        let mut saved = self.saved.lock().unwrap();
        let backend = &self.work.backend;
        let mut state = self.state.lock().unwrap();
        let mut frame = self.frame(&saved, &state)?;
        frame.upload(backend)?;
        self.check()?;
        state.dirty.clear();
        drop(state);
        if let Err(e) = commit(backend, &frame.manifest) {
            self.state.lock().unwrap().dirty.extend(frame.changes);
            return Err(e);
        }
        *saved = frame.manifest;
        Ok(frame.changes.len())
    }
    fn transfer(
        &self,
        offset: u64,
        len: usize,
        write: bool,
        operation: impl FnOnce(&File) -> Result<()>,
    ) -> Result<()> {
        self.check()?;
        let start = offset as usize;
        let end = start + len;
        let low = start / BLOCK;
        let high = if len == 0 { low } else { end.div_ceil(BLOCK) };
        let replaces = |i: usize| write && start <= i * BLOCK && end >= (i + 1) * BLOCK;
        for i in low..high {
            if replaces(i) {
                continue;
            }
            self.work
                .load(i)
                .with_context(|| format!("loading block {i}"))
                .inspect_err(|error| self.fault(error))?;
        }
        let mut state = self.state.lock().unwrap();
        if !state.ready {
            state.hot.extend(low..high);
        }
        if write && len >= BLOCK {
            for slot in &self.work.slots[start.div_ceil(BLOCK)..end / BLOCK] {
                *slot.lock().unwrap() = None;
            }
        }
        operation(&self.work.file).inspect_err(|error| self.fault(error))?;
        if write {
            state.dirty.extend(low..high);
            if self.live.is_some() && state.pending.len() <= MAX_PAGES && len != 0 {
                state
                    .pending
                    .extend((start / PAGE..end.div_ceil(PAGE)).take(MAX_PAGES + 1));
            }
        }
        Ok(())
    }
    pub fn fault(&self, error: &anyhow::Error) {
        self.work.fault.get_or_init(|| format!("{error:#}"));
    }
    pub fn read(&mut self, offset: u64, buf: &mut [u8]) -> Result<()> {
        self.transfer(offset, buf.len(), false, |f| {
            Ok(f.read_exact_at(buf, offset)?)
        })
    }
    pub fn write(&mut self, offset: u64, buf: &[u8]) -> Result<()> {
        self.transfer(
            offset,
            buf.len(),
            true,
            |f| Ok(f.write_all_at(buf, offset)?),
        )
    }
    #[cfg(target_os = "linux")]
    pub fn trim(&mut self, offset: u64, len: usize) -> Result<()> {
        use rustix::fs::{FallocateFlags, fallocate};
        use rustix::io::Errno;
        self.transfer(offset, len, true, |f| {
            let flags = FallocateFlags::PUNCH_HOLE | FallocateFlags::KEEP_SIZE;
            match fallocate(f, flags, offset, len as u64) {
                Ok(()) => Ok(()),
                Err(Errno::OPNOTSUPP | Errno::NOSYS | Errno::INVAL) => {
                    const ZERO: &[u8] = &[0; 65536];
                    for i in (0..len).step_by(ZERO.len()) {
                        f.write_all_at(&ZERO[..ZERO.len().min(len - i)], offset + i as u64)?;
                    }
                    Ok(())
                }
                Err(error) => Err(error.into()),
            }
        })
    }
    pub fn flush(&mut self) -> Result<()> {
        self.transfer(0, 0, false, |f| Ok(f.sync_data()?))?;
        if let Some(head) = self.live.clone() {
            head.lock()
                .unwrap()
                .flush(self)
                .inspect_err(|e| self.fault(e))?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture() -> Result<(tempfile::TempDir, Backend, Disk)> {
        let dir = tempfile::tempdir()?;
        let root = dir.path();
        let backend = Backend {
            store: Store::local_test(root),
            cache: Some(root.join("cache")),
            fetched: Arc::default(),
        };
        let file = tempfile::tempfile_in(root)?;
        file.set_len((2 * BLOCK) as u64)?;
        file.write_all_at(b"original", 0)?;
        backend.store.initialize()?;
        backend.import(Entry::vacant(&backend.store, "base")?, &file)?;
        let (disk, _) = Disk::open(backend.clone(), "base", root)?;
        Ok((dir, backend, disk))
    }

    #[test]
    fn recapture_reuses_confirmed_blocks_and_forgets_holes() -> Result<()> {
        let (dir, backend, _) = fixture()?;
        let root = dir.path();
        let file = tempfile::tempfile_in(root)?;
        file.set_len((2 * BLOCK) as u64)?;
        file.write_all_at(b"same", 0)?;
        file.write_all_at(b"former", BLOCK as u64)?;
        let first = backend.image(&file)?;
        let mut previous = Some(first.clone());
        let capture =
            |last: &mut Option<Manifest>| Frame::raw(file.try_clone()?)?.remember(&backend, last);
        fs::rename(root.join("blocks"), root.join("original"))?;
        File::create(root.join("blocks"))?;
        assert_eq!(capture(&mut previous)?.blocks, first.blocks);
        file.write_all_at(b"edit", 0)?;
        assert!(capture(&mut previous).is_err());
        assert_eq!(previous.as_ref().unwrap().blocks, first.blocks);
        fs::remove_file(root.join("blocks"))?;
        fs::rename(root.join("original"), root.join("blocks"))?;
        file.set_len(BLOCK as u64)?;
        file.set_len((2 * BLOCK) as u64)?;
        let edited = capture(&mut previous)?;
        assert_eq!(
            &backend.fetch(edited.blocks[0].as_ref().unwrap())?[..4],
            b"edit"
        );
        assert!(edited.blocks[1].is_none());
        assert_eq!(previous.unwrap().blocks, edited.blocks);
        Ok(())
    }

    #[test]
    fn only_flushed_pages_survive_loss_of_the_runner() -> Result<()> {
        let (dir, backend, mut disk) = fixture()?;
        let root = dir.path();
        let mut head = Entry::read(&backend.store, "live")?.head;
        head.phase = Phase::Running {
            token: id(),
            runner: None,
        };
        head.advance(&disk)?;
        disk.live = Some(Arc::new(Mutex::new(head)));
        let revision = || Entry::read(&backend.store, "live");
        let mut stale = revision()?.head;
        let before = revision()?.head.current();
        disk.flush()?;
        assert_eq!(before, revision()?.head.current());
        for byte in 0..=MAX_DELTAS {
            disk.write((BLOCK - 1) as u64, &[byte, byte])?;
            disk.flush()?;
        }
        assert_eq!(fs::read_dir(root.join("env-live"))?.count(), 2);
        assert!(stale.advance(&disk).is_err());
        assert_eq!(fs::read_dir(root.join("env-live"))?.count(), 2);
        let base = revision()?.head.current();
        assert_eq!(
            base,
            Some(disk.live.as_ref().unwrap().lock().unwrap().basis())
        );
        disk.write(10, b"ack")?;
        disk.write(11, b"bc")?;
        disk.flush()?;
        disk.write(10, b"bad")?;
        assert!(revision()?.attach(&backend, root, root).is_err());
        let (durable, mut other) = revision()?.replay(&backend, root)?;
        assert_eq!(durable.depth, 1);
        let mut data = [0; 3];
        other.read(10, &mut data)?;
        assert_eq!(&data, b"abc");
        other.read((BLOCK - 1) as u64, &mut data[..2])?;
        assert_eq!(data[..2], [MAX_DELTAS; 2]);
        disk.write(50, b"later")?;
        disk.flush()?;
        fs::remove_file(root.join(durable.current().unwrap()))?;
        assert!(revision()?.replay(&backend, root).is_err());
        Ok(())
    }

    #[test]
    fn a_conflicting_flush_fails_closed() -> Result<()> {
        let (dir, backend, mut disk) = fixture()?;
        let mut head = Entry::read(&backend.store, "live")?.head;
        head.phase = Phase::Running {
            token: id(),
            runner: None,
        };
        head.advance(&disk)?;
        let mut rival = Entry::read(&backend.store, "live")?.head;
        disk.live = Some(Arc::new(Mutex::new(head)));
        disk.write(1, b"late")?;
        rival.advance(&disk)?;
        let basis = serde_json::to_vec(&*disk.saved.lock().unwrap())?;
        let rescue = Entry::vacant(&backend.store, "rescue")?;
        assert!(disk.save_copy(rescue, dir.path()).is_err());
        assert!(Entry::vacant(&backend.store, "rescue").is_ok());
        assert_eq!(basis, serde_json::to_vec(&*disk.saved.lock().unwrap())?);
        assert!(disk.flush().is_err());
        assert!(disk.check().is_err());
        assert_eq!(
            Entry::read(&backend.store, "live")?.head.current(),
            rival.current()
        );
        assert!(disk.save("wrong").is_err());
        Ok(())
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn discarded_ranges_stay_zero_after_reopening() -> Result<()> {
        let (dir, backend, mut disk) = fixture()?;
        let root = dir.path();
        disk.write(BLOCK as u64, b"remove")?;
        let mut branch = Disk::mapped(backend.clone(), disk.snapshot()?, root, Load::Resume)?;
        branch.trim(1, 6)?;
        branch.trim(BLOCK as u64, BLOCK)?;
        branch.save("trimmed")?;
        let (mut reopened, _) = Disk::open(backend, "trimmed", root)?;
        let mut bytes = [1; 8];
        for copy in [&mut branch, &mut reopened] {
            copy.read(0, &mut bytes)?;
            assert_eq!(bytes, *b"o\0\0\0\0\0\0l");
            copy.read(BLOCK as u64, &mut bytes)?;
            assert_eq!(bytes, [0; 8]);
        }
        disk.read(BLOCK as u64, &mut bytes)?;
        assert_eq!(&bytes[..6], b"remove");
        Ok(())
    }

    #[test]
    fn saving_live_files_does_not_replace_the_source_revision() -> Result<()> {
        let (dir, backend, mut disk) = fixture()?;
        let root = dir.path();
        let mut parent = Entry::read(&backend.store, "live")?.head;
        parent.phase = Phase::Running {
            token: id(),
            runner: None,
        };
        parent.config.memory = 2048;
        parent.advance(&disk)?;
        disk.live = Some(Arc::new(Mutex::new(parent)));
        disk.write(16, b"before")?;
        disk.flush()?;
        let revision = Entry::read(&backend.store, "live")?.head.current();
        let child = Entry::vacant(&backend.store, "copy")?;
        let (_, copy_id) = disk.save_copy(child, root)?;
        assert_eq!(
            Entry::read(&backend.store, "live")?.head.current(),
            revision
        );
        disk.write(16, b"after!")?;
        disk.flush()?;
        let current = Entry::read(&backend.store, "live")?;
        let (_, mut original) = current.replay(&backend, root)?;
        let (mut copy, saved) = Disk::open(backend, "copy", root)?;
        assert_eq!(copy_id, saved.id);
        assert_eq!(saved.config.memory, 2048);
        let mut buf = [0; 6];
        original.read(16, &mut buf)?;
        assert_eq!(&buf, b"after!");
        copy.read(16, &mut buf)?;
        assert_eq!(&buf, b"before");
        Ok(())
    }

    #[test]
    fn exclusive_disk_publishes_without_a_scratch_copy() -> Result<()> {
        let (dir, backend, mut disk) = fixture()?;
        let root = dir.path();
        disk.write(0, b"edited")?;
        let unavailable = root.join("missing");
        let writer = disk.clone();
        assert!(disk.frozen(&unavailable).is_err());
        disk.live = Some(Arc::new(Mutex::new(
            Entry::read(&backend.store, "base")?.head,
        )));
        let copy = Entry::vacant(&backend.store, "busy")?;
        assert!(disk.save_copy(copy, &unavailable).is_err());
        assert!(Entry::vacant(&backend.store, "busy").is_ok());
        disk.save("done")?;
        drop(writer);
        let (mut reader, _) = Disk::open(backend, "done", root)?;
        let mut buf = [0; 6];
        reader.read(0, &mut buf)?;
        assert_eq!(&buf, b"edited");
        Ok(())
    }

    #[test]
    fn conflicting_checkpoint_preserves_both_disks() -> Result<()> {
        let (dir, backend, mut disk) = fixture()?;
        let root = dir.path();
        let mut winner = Entry::read(&backend.store, "vm")?.head;
        let mut stale = Entry::read(&backend.store, "vm")?.head;
        stale.config = Config {
            memory: 2070,
            cpus: 3,
            internet: true,
        };
        disk.write(0, b"winner")?;
        let (_, key, published) = winner.checkpoint(&mut disk)?;
        assert!(matches!(published, Publication::Confirmed));
        assert_eq!(winner.current().as_deref(), Some(key.as_str()));
        assert_eq!(backend.store.computers()?, ["base", "vm"]);
        disk.write(0, b"second")?;
        let (_, recovery, published) = stale.checkpoint(&mut disk)?;
        assert!(matches!(published, Publication::Unconfirmed(_)));
        assert!(recovery.starts_with("recovery-"));
        let backup = Entry::read(&backend.store, &recovery)?;
        assert_ne!(backup.head.id, stale.id);
        assert_ne!(backup.head.id, winner.id);
        assert_eq!(backup.state(), Some("stopped"));
        assert_eq!(backup.head.config.memory, stale.config.memory);
        assert_eq!(backup.head.config.cpus, stale.config.cpus);
        assert_eq!(backup.head.config.internet, stale.config.internet);
        assert_eq!(
            Entry::read(&backend.store, "vm")?.head.current(),
            Some(key.clone())
        );
        for (name, expected) in [("vm", b"winner"), (recovery.as_str(), b"second")] {
            let (mut reader, _) = Disk::open(backend.clone(), name, root)?;
            let mut data = [0; 6];
            reader.read(0, &mut data)?;
            assert_eq!(&data, expected);
        }
        Ok(())
    }

    #[test]
    fn concurrent_imports_and_rejected_saves_share_verified_blocks() -> Result<()> {
        let (dir, backend, mut disk) = fixture()?;
        let root = dir.path();
        let count = || fs::read_dir(root.join("blocks")).unwrap().count();
        let file = tempfile::tempfile_in(root)?;
        file.set_len((BLOCK * 2) as u64)?;
        for offset in [0, BLOCK as u64] {
            file.write_all_at(b"changed", offset)?;
        }
        let slot = |name| Entry::vacant(&backend.store, name);
        let late = slot("a")?;
        let (a, b) = rayon::join(
            || backend.import(slot("a")?, &file),
            || backend.import(slot("b")?, &file),
        );
        a?;
        b?;
        assert_eq!(count(), 2);
        disk.write(0, b"edited")?;
        assert!(disk.save("base").is_err());
        assert_eq!(count(), 3);
        disk.save("retry")?;
        assert_eq!(count(), 3);
        for (name, expected) in [
            ("a", b"changed".as_slice()),
            ("b", b"changed"),
            ("retry", b"edited"),
        ] {
            let (mut reopened, _) = Disk::open(backend.clone(), name, root)?;
            let mut data = vec![0; expected.len()];
            reopened.read(0, &mut data)?;
            assert_eq!(data, expected);
        }
        Entry::read(&backend.store, "a")?.delete(&backend.store)?;
        assert!(backend.import(late, &file).is_err());
        assert!(slot("a").is_ok());
        for f in fs::read_dir(root.join("blocks"))? {
            fs::write(f?.path(), b"broken")?;
        }
        assert!(backend.import(slot("broken")?, &file).is_err());
        assert!(!root.join("env-broken").exists());
        Ok(())
    }

    #[test]
    fn fork_preserves_zero_overwrites_and_unsaved_blocks() -> Result<()> {
        let (dir, backend, mut parent) = fixture()?;
        let root = dir.path();
        parent.write(0, &[0; 8])?;
        parent.write(BLOCK as u64, b"a")?;
        let image = parent.snapshot()?;
        parent.write(BLOCK as u64, b"b")?;
        let mut branch = Disk::mapped(backend.clone(), image, root, Load::Resume)?;
        assert_eq!(backend.store.computers()?, ["base"]);
        assert_eq!(branch.save("child")?, 0);
        assert_eq!(parent.save("parent")?, 1);
        assert_eq!(branch.saved.lock().unwrap().hot, vec![0, 1]);
        for (name, value) in [("child", b'a'), ("parent", b'b')] {
            let (mut disk, _) = Disk::open(backend.clone(), name, root)?;
            let mut data = [1; 8];
            disk.read(0, &mut data)?;
            assert_eq!(data, [0; 8]);
            disk.read(BLOCK as u64, &mut data)?;
            assert_eq!(data[0], value);
        }
        Ok(())
    }

    #[test]
    fn rejects_out_of_range_fork_blocks_before_saving() -> Result<()> {
        let (dir, backend, mut disk) = fixture()?;
        let mut image = disk.snapshot()?;
        image.hot.push(2);
        assert!(Disk::mapped(backend.clone(), image.clone(), dir.path(), Load::Resume).is_err());
        image.hot.clear();
        image.blocks.clear();
        assert!(Disk::mapped(backend, image, dir.path(), Load::Resume).is_err());
        Ok(())
    }

    #[test]
    fn ram_and_disk_share_verified_cache_slots() -> Result<()> {
        let (dir, backend, _) = fixture()?;
        let cache = dir.path().join("cache");
        fs::create_dir(&cache)?;
        let ram = backend.for_memory();
        let data = vec![3; BLOCK];
        let packed = zstd::bulk::compress(&data, 1)?;
        let block = backend.store.block_id(&packed);
        backend.store.put(&format!("blocks/{block}"), &packed)?;
        let start = std::sync::Barrier::new(8);
        std::thread::scope(|scope| {
            for _ in 0..8 {
                scope.spawn(|| {
                    start.wait();
                    assert_eq!(ram.fetch(&block).unwrap(), data);
                });
            }
        });
        assert_eq!(ram.fetch(&block)?, data);
        assert_eq!(ram.bytes(), packed.len() as u64);
        assert_eq!(backend.fetch(&block)?, data);
        assert_eq!(backend.bytes(), 0);

        let slot = cache.join(&block[..3]);
        assert_ne!(fs::read(&slot)?, packed);
        fs::write(&slot, b"interrupted")?;
        assert_eq!(backend.fetch(&block)?, data);
        assert_eq!(backend.bytes(), packed.len() as u64);
        let other = format!("{}{}", &block[..3], "f".repeat(61));
        assert!(ram.fetch(&other).is_err());
        assert_eq!(ram.fetch(&block)?, data);
        assert_eq!(ram.bytes(), packed.len() as u64);
        Ok(())
    }

    #[test]
    fn ram_is_complete_before_running_even_when_only_one_block_is_hot() -> Result<()> {
        let (dir, backend, _) = fixture()?;
        let root = dir.path();
        let file = tempfile::tempfile_in(root)?;
        file.set_len((3 * BLOCK) as u64)?;
        file.write_all_at(b"hot", 0)?;
        file.write_all_at(b"cold", (2 * BLOCK) as u64)?;
        let ram = backend.for_memory();
        let mut pages = ram.image(&file)?;
        pages.hot = vec![0];
        let path = root.join("memory");
        let restore = || pages.restore(&ram, &path, 6);
        assert!(pages.restore(&ram, &path, 8).is_err());
        restore()?;
        let read = fs::read(&path)?;
        assert_eq!(&read[..3], b"hot");
        assert!(read[BLOCK..2 * BLOCK].iter().all(|&b| b == 0));
        assert_eq!(&read[2 * BLOCK..2 * BLOCK + 4], b"cold");
        let cold = root.join("blocks").join(pages.blocks[2].as_ref().unwrap());
        fs::write(cold, b"damaged")?;
        assert!(restore().is_err());
        Ok(())
    }

    #[test]
    fn full_replacement_never_fetches_old_bytes() -> Result<()> {
        let (dir, backend, _) = fixture()?;
        let root = dir.path();
        let cold = backend.for_memory();
        let (mut disk, _) = Disk::open(cold.clone(), "base", root)?;
        disk.write(0, &vec![7; BLOCK])?;
        disk.work.load(0)?;
        assert_eq!(cold.bytes(), 0);
        disk.save("replacement")?;
        let (mut reopened, _) = Disk::open(backend, "replacement", root)?;
        let mut data = vec![0; BLOCK];
        reopened.read(0, &mut data)?;
        assert_eq!(data, vec![7; BLOCK]);
        Ok(())
    }

    #[test]
    fn failed_prefetch_does_not_poison_demand_reads() -> Result<()> {
        let (dir, _, mut disk) = fixture()?;
        let path = dir
            .path()
            .join("blocks")
            .join(disk.saved.lock().unwrap().blocks[0].as_ref().unwrap());
        let wire = fs::read(&path)?;
        fs::write(&path, b"incomplete")?;
        assert!(disk.work.load(0).is_err());
        fs::write(path, wire)?;
        let mut data = [0; 8];
        disk.read(0, &mut data)?;
        assert_eq!(&data, b"original");
        Ok(())
    }

    #[test]
    fn rejected_checkpoint_preserves_changes_without_altering_prior_save() -> Result<()> {
        let (dir, backend, mut disk) = fixture()?;
        let root = dir.path();
        let offset = BLOCK as u64 - 2;
        disk.write(offset, b"aaaa")?;
        assert_eq!(disk.save("first")?, 2);
        disk.write(offset, b"bbbb")?;
        assert!(disk.save("first").is_err());
        assert_eq!(disk.save("next")?, 2);
        for (name, expected) in [("first", b"aaaa"), ("next", b"bbbb")] {
            let (mut reopened, _) = Disk::open(backend.clone(), name, root)?;
            let mut bytes = [0; 4];
            reopened.read(offset, &mut bytes)?;
            assert_eq!(&bytes, expected);
        }
        Ok(())
    }

    #[test]
    fn lost_device_connection_blocks_checkpoint() -> Result<()> {
        use std::os::unix::net::{UnixListener, UnixStream};
        let (dir, _, mut disk) = fixture()?;
        let path = dir.path().join("socket");
        let listener = UnixListener::bind(&path)?;
        drop(UnixStream::connect(&path)?);
        assert!(crate::nbd::serve(listener, disk.clone()).is_err());
        assert!(disk.save("lost").is_err());
        Ok(())
    }

    #[test]
    fn snapshot_rejects_unsynced_work_even_without_a_guest_flush() -> Result<()> {
        let (dir, backend, mut disk) = fixture()?;
        let original = disk.work.file.try_clone()?;
        Arc::get_mut(&mut disk.work).unwrap().file = File::open("/dev/null")?;
        assert!(disk.save("broken").is_err());
        Arc::get_mut(&mut disk.work).unwrap().file = original;
        assert!(disk.frozen(dir.path()).is_err());
        assert_eq!(backend.store.computers()?, ["base"]);
        Ok(())
    }

    #[test]
    fn write_and_flush_errors_prevent_publication() -> Result<()> {
        for write in [true, false] {
            let (_dir, backend, mut disk) = fixture()?;
            let work = Arc::get_mut(&mut disk.work).unwrap();
            work.file = File::open(if write { "/" } else { "/dev/null" })?;
            let result = if write {
                disk.write(BLOCK as u64, b"x")
            } else {
                disk.flush()
            };
            assert!(result.is_err());
            assert!(disk.check().is_err());
            assert!(disk.save("broken").is_err());
            assert_eq!(backend.store.computers()?, ["base"]);
        }
        Ok(())
    }

    #[test]
    fn fork_shares_blocks_and_preserves_partial_edits_after_parent_deletion() -> Result<()> {
        use std::os::unix::fs::MetadataExt;
        let (dir, backend, mut parent) = fixture()?;
        let root = dir.path();
        let at = BLOCK as u64 - 2;
        parent.write(at, b"abcd")?;
        parent.save("parent")?;
        let image = parent.snapshot()?;
        let fork = |image| Disk::mapped(backend.clone(), image, root, Load::Resume);
        let mut child = fork(image.clone())?;
        let mut other = fork(image)?;
        Entry::read(&backend.store, "parent")?.delete(&backend.store)?;
        drop(parent);
        assert_eq!(child.work.file.metadata()?.blocks(), 0);
        assert_eq!(other.work.file.metadata()?.blocks(), 0);
        let mut data = [0; 4];
        child.read(at, &mut data)?;
        assert_eq!(&data, b"abcd");
        let loaded = child.work.file.metadata()?.blocks();
        child.write(512, &[])?;
        assert_eq!(child.work.file.metadata()?.blocks(), loaded);
        child.write(at, b"z")?;
        child.read(at, &mut data)?;
        assert_eq!(&data, b"zbcd");
        let mut mixed = fork(child.snapshot()?)?;
        mixed.read(at, &mut data)?;
        assert_eq!(&data, b"zbcd");
        child.write(at, b"a")?;
        child.write(at + 1, b"XY")?;
        child.read(at, &mut data)?;
        assert_eq!(&data, b"aXYd");
        let image = other.snapshot()?;
        other.save("still-shared")?;
        other.write(512, &[])?;
        assert_eq!(other.save("unchanged")?, 0);
        other.read(at, &mut data)?;
        assert_eq!(&data, b"abcd");
        let mut nested = fork(image)?;
        nested.read(at, &mut data)?;
        assert_eq!(&data, b"abcd");
        Ok(())
    }

    #[test]
    fn paused_copy_is_local_and_parent_keeps_later_changes() -> Result<()> {
        let (dir, backend, mut disk) = fixture()?;
        let root = dir.path();
        let pos = BLOCK as u64 - 2;
        disk.write(pos, b"old!")?;
        let count = || fs::read_dir(root.join("blocks")).unwrap().count();
        let before = count();
        let frozen = disk.frozen(root)?;
        assert_eq!(count(), before);
        disk.write(pos, b"new!")?;
        assert_eq!(disk.save("parent")?, 2);
        let mut branch =
            Disk::mapped(backend.clone(), frozen.store(&backend)?, root, Load::Resume)?;
        let mut bytes = [0; 4];
        branch.read(pos, &mut bytes)?;
        assert_eq!(&bytes, b"old!");
        Disk::open(backend, "parent", root)?
            .0
            .read(pos, &mut bytes)?;
        assert_eq!(&bytes, b"new!");
        Ok(())
    }

    #[test]
    fn saving_a_fork_preserves_writes_during_publication() -> Result<()> {
        let (dir, backend, mut parent) = fixture()?;
        let root = dir.path();
        let at = BLOCK as u64 - 2;
        parent.write(at, b"abcd")?;
        let mut child = Disk::mapped(backend.clone(), parent.snapshot()?, root, Load::Resume)?;
        child.write(at, b"x")?;
        let mut writer = child.clone();
        let rejected = child.update(|_, _| {
            writer.write(at + 1, b"y")?;
            anyhow::bail!("publication rejected")
        });
        assert!(rejected.is_err());
        assert_eq!(
            child.update(|store, next| {
                std::thread::spawn(move || writer.write(at + 2, b"z"))
                    .join()
                    .unwrap()?;
                store.copy("before", next, Config::default()).map(drop)
            })?,
            1
        );
        assert_eq!(child.save("after")?, 1);
        for (name, expected) in [("before", b"xycd"), ("after", b"xyzd")] {
            let (mut reopened, _) = Disk::open(backend.clone(), name, root)?;
            let mut bytes = [0; 4];
            reopened.read(at, &mut bytes)?;
            assert_eq!(&bytes, expected);
        }
        Ok(())
    }

    #[test]
    fn pack_keeps_shared_blocks_and_rejects_missing_payloads() -> Result<()> {
        let (dir, backend, mut disk) = fixture()?;
        let root = dir.path();
        let store = &backend.store;
        let save = tempfile::tempdir()?;
        let path = save.path().join("packed");
        std::os::unix::fs::symlink(root, save.path().join("link"))?;
        assert!(pack(store, &save.path().join("link/inside")).is_err());
        assert!(!root.join("inside").exists());
        disk.save("shared")?;
        Entry::read(store, "base")?.delete(store)?;
        disk.write(0, b"temporary")?;
        disk.save("gone")?;
        Entry::read(store, "gone")?.delete(store)?;
        let keys = retained(store)?;
        assert_eq!(keys.len(), 2);
        let block = keys.iter().find(|k| k.starts_with("blocks/")).unwrap();
        let data = fs::read(root.join(block))?;
        fs::remove_file(root.join(block))?;
        assert!(pack(store, &path).is_err());
        assert!(!path.exists());
        fs::write(root.join(block), data)?;
        pack(store, &path)?;
        assert!(pack(store, &path).is_err());
        let target = store.local_at(&path)?;
        store.initialize()?;
        assert_ne!(target.identity()?, store.identity()?);
        assert_eq!(target.computers()?, ["shared"]);
        assert_eq!(retained(&target)?, keys);
        assert_eq!(fs::read_dir(path.join("blocks"))?.count(), 1);
        assert_eq!(target.get(block)?, store.get(block)?);
        Ok(())
    }

    #[test]
    fn provision_survives_lost_replies_changes_and_retirement() -> Result<()> {
        let (root, backend, mut disk) = fixture()?;
        let source = format!("base@{}", Entry::read(&backend.store, "base")?.head.id);
        let create = || backend.provision(&source, "a", "task-1");
        let (one, two) = rayon::join(create, create);
        let id = one?;
        assert_eq!(id, two?);
        assert!(backend.provision(&source, "a", "task-2").is_err());
        disk.save("another")?;
        let other = Entry::read(&backend.store, "another")?.head.id;
        assert!(
            backend
                .provision(&format!("another@{other}"), "a", "task-1")
                .is_err()
        );
        let pin = format!("a@{id}");
        let (mut child, head) = Disk::open(backend.clone(), &pin, root.path())?;
        child.write(0, b"edited")?;
        child.commit(head)?;
        assert_eq!(create()?, id);
        let (mut child, _) = Disk::open(backend.clone(), &pin, root.path())?;
        let mut bytes = [0; 6];
        child.read(0, &mut bytes)?;
        assert_eq!(&bytes, b"edited");
        Entry::read(&backend.store, &pin)?.delete(&backend.store)?;
        assert!(create().is_err());
        disk.save("a")?;
        assert!(Entry::read(&backend.store, &pin).is_err());
        assert!(create().is_err());
        Entry::read(&backend.store, "a")?.delete(&backend.store)?;
        let dest = tempfile::tempdir()?;
        let path = dest.path().join("packed");
        pack(&backend.store, &path)?;
        let packed = Backend {
            store: backend.store.local_at(&path)?,
            ..backend
        };
        assert!(packed.provision(&source, "a", "task-1").is_err());
        assert!(packed.provision(&source, "a", "task-2").is_err());
        Ok(())
    }

    #[test]
    fn deleted_names_do_not_accept_stale_writers() -> Result<()> {
        let (dir, backend, mut base) = fixture()?;
        let root = dir.path();
        let open = || Disk::open(backend.clone(), "job", root);
        let read = || Entry::read(&backend.store, "job");
        assert!(open().is_err());
        base.save("job")?;
        let (mut disk, mut first) = open()?;
        first.config.memory = 768;
        disk.commit(first)?;
        let (mut stale, head) = open()?;
        assert_eq!(head.config.memory, 768);
        let old = read()?;
        old.delete(&backend.store)?;
        assert!(read()?.state().is_none());
        assert!(open().is_err());
        base.save("job")?;
        let (mut fresh, new) = open()?;
        assert_eq!(new.config.memory, 1024);
        fresh.commit(new)?;
        assert!(stale.commit(head).is_err());
        assert!(old.delete(&backend.store).is_err());
        assert_eq!(read()?.state(), Some("stopped"));
        Ok(())
    }

    #[test]
    fn environment_only_accepts_one_successor() -> Result<()> {
        let (dir, backend, mut base) = fixture()?;
        let root = dir.path();
        let open = || Disk::open(backend.clone(), "job", root);
        assert!(open().is_err());
        base.save("job")?;
        let (mut stale, first) = open()?;
        stale.write(0, b"stale")?;
        for i in 1..=33u8 {
            let (mut disk, key) = open()?;
            assert_eq!(
                key.next()?,
                format!("env-job/{:020}", u64::MAX - 1 - u64::from(i))
            );
            if i > 1 {
                let mut byte = [0];
                disk.read(0, &mut byte)?;
                assert_eq!(byte, [i - 1]);
            }
            disk.write(0, &[i])?;
            disk.commit(key)?;
        }
        assert!(stale.commit(first).is_err());
        assert!(Entry::vacant(&backend.store, "job").is_err());
        let mut byte = [0];
        open()?.0.read(0, &mut byte)?;
        assert_eq!(byte, [33]);
        fs::write(
            root.join(format!("env-job/{:020}", u64::MAX - 34)),
            b"broken",
        )?;
        assert!(open().is_err());
        Ok(())
    }
}
