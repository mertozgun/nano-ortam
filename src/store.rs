use aes_gcm::{
    Aes256Gcm, KeyInit, Nonce,
    aead::{AeadCore, AeadInPlace, OsRng},
};
use anyhow::{Context, Result, anyhow, ensure};
use curl::easy::{Easy, List};
use hmac::{Hmac, Mac};
use rustix::fs::{AtFlags, Mode, OFlags, linkat, mkdirat, openat, unlinkat};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::{
    cell::RefCell,
    env, fs,
    io::{Read, Write},
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};

const MAX_OBJECT: usize = 64 * 1024 * 1024;
const NONCE: usize = 12;
const OVERHEAD: usize = NONCE + 16;
const MAX_WIRE: usize = MAX_OBJECT + OVERHEAD;

#[derive(Debug)]
pub struct Linked;
impl std::fmt::Display for Linked {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("object linked but directory sync failed")
    }
}

#[derive(Clone)]
pub struct Store {
    cipher: Arc<Aes256Gcm>,
    address: Hmac<Sha256>,
    backend: Arc<Backend>,
}

enum Backend {
    Local(Directory),
    Remote(S3),
}

struct Directory {
    path: PathBuf,
    root: fs::File,
}

impl Directory {
    fn open(path: &Path, create: bool) -> Result<Self> {
        if create {
            fs::create_dir_all(path)?;
        }
        Ok(Self {
            path: path.into(),
            root: fs::File::open(path)?,
        })
    }

    fn read(&self, key: &str) -> std::io::Result<fs::File> {
        let flags = OFlags::RDONLY | OFlags::CLOEXEC;
        Ok(openat(&self.root, key, flags, Mode::empty())?.into())
    }

    fn confirm(&self, folder: &fs::File) -> Result<()> {
        folder
            .sync_all()
            .and_then(|_| self.root.sync_all())
            .context(Linked)?;
        self.path().context(Linked)?;
        Ok(())
    }

    fn path(&self) -> Result<&Path> {
        let expected = self.root.metadata()?;
        let current = self.path.metadata()?;
        ensure!(
            (expected.dev(), expected.ino()) == (current.dev(), current.ino()),
            "store directory changed"
        );
        Ok(&self.path)
    }
}

fn valid(path: &str) -> bool {
    path.split('/').all(|name| {
        !matches!(name, "" | "." | "..")
            && name
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || b"-_.".contains(&c))
    })
}

fn setting(name: &str) -> Result<String> {
    env::var(name)
        .ok()
        .filter(|v| !v.is_empty())
        .with_context(|| format!("set {name}"))
}

impl Store {
    #[cfg(test)]
    pub fn local_test(path: &std::path::Path) -> Self {
        Self::new(
            Backend::Local(Directory::open(path, false).unwrap()),
            &[1; 32],
        )
    }

    fn new(backend: Backend, key: &[u8; 32]) -> Self {
        let mut derive = <Hmac<Sha256> as Mac>::new_from_slice(key).unwrap();
        derive.update(b"ortam block address v1");
        Self {
            cipher: Arc::new(Aes256Gcm::new(key.into())),
            address: <Hmac<Sha256> as Mac>::new_from_slice(&derive.finalize().into_bytes())
                .unwrap(),
            backend: Arc::new(backend),
        }
    }

    pub fn remote(&self) -> bool {
        matches!(*self.backend, Backend::Remote(_))
    }

    pub fn identity(&self) -> Result<String> {
        let location = match &*self.backend {
            Backend::Local(_) => String::from_utf8(self.get("identity")?)?,
            Backend::Remote(s3) => format!("{}{}", s3.bucket_url, s3.prefix),
        };
        Ok(self.block_id(location.as_bytes()))
    }

    pub fn check_destination(&self, parent: &std::path::Path) -> Result<()> {
        if let Backend::Local(source) = &*self.backend {
            ensure!(
                !parent
                    .canonicalize()?
                    .starts_with(source.path()?.canonicalize()?),
                "choose a destination outside the source store"
            );
        }
        Ok(())
    }

    pub fn initialize(&self) -> Result<()> {
        if let Err(error) = self.get("identity") {
            if !self.computers()?.is_empty() {
                return Err(error.context("cannot verify existing store"));
            }
            if let Backend::Local(dir) = &*self.backend {
                for parent in dir.path()?.canonicalize()?.ancestors().skip(1) {
                    if let Err(rustix::io::Errno::ACCESS) =
                        rustix::fs::access(parent, rustix::fs::Access::WRITE_OK)
                    {
                        break;
                    }
                    fs::File::open(parent)
                        .and_then(|dir| dir.sync_all())
                        .with_context(|| format!("syncing store path {}", parent.display()))?;
                }
            }
            self.put("identity", crate::disk::id().as_bytes())?;
        }
        Ok(())
    }

    pub fn block_id(&self, bytes: &[u8]) -> String {
        let mut mac = self.address.clone();
        mac.update(bytes);
        hex::encode(mac.finalize().into_bytes())
    }

    pub fn local_at(&self, home: &Path) -> Result<Self> {
        Ok(Self {
            backend: Arc::new(Backend::Local(Directory::open(home, false)?)),
            ..self.clone()
        })
    }
    pub fn open(home: &std::path::Path, import: bool) -> Result<Self> {
        let (root, key) =
            if env::var_os("ORTAM_STORE").is_none() && env::var_os("ORTAM_KEY_FILE").is_none() {
                let path = home.join("store");
                let key = home.join("key");
                if import && !path.try_exists()? && !key.try_exists()? {
                    let mut temp = tempfile::NamedTempFile::new_in(home)?;
                    temp.write_all(hex::encode(Aes256Gcm::generate_key(&mut OsRng)).as_bytes())?;
                    temp.as_file().sync_all()?;
                    temp.persist_noclobber(&key)?;
                    fs::File::open(home)?.sync_all()?;
                }
                (Backend::Local(Directory::open(&path, import)?), key)
            } else {
                let path = setting("ORTAM_STORE")?;
                let root = match path.strip_prefix("s3://") {
                    Some(target) => Backend::Remote(S3::open(target.trim_end_matches('/'))?),
                    None => {
                        ensure!(
                            !path.contains("://"),
                            "expected a local directory or s3://bucket/prefix"
                        );
                        Backend::Local(Directory::open(Path::new(&path), import)?)
                    }
                };
                (root, PathBuf::from(setting("ORTAM_KEY_FILE")?))
            };
        let key =
            fs::read_to_string(&key).with_context(|| format!("reading key {}", key.display()))?;
        let mut bytes = [0; 32];
        hex::decode_to_slice(key.trim(), &mut bytes)
            .context("expected 64 hex digits in ORTAM_KEY_FILE")?;
        let store = Self::new(root, &bytes);
        if import {
            store.initialize()?;
        }
        if let Ok(expected) = env::var("ORTAM_FLEET_STORE") {
            ensure!(
                expected == crate::fleet::member_store(&store.identity()?),
                "runner uses a different store or Ortam version"
            );
        }
        Ok(store)
    }

    pub fn discard_delta(&self, key: &str) {
        if let Backend::Local(dir) = &*self.backend {
            let _ = unlinkat(&dir.root, key, AtFlags::empty());
        }
    }

    pub fn seal(&self, key: &str, bytes: &[u8]) -> Result<Vec<u8>> {
        let nonce = Aes256Gcm::generate_nonce(&mut OsRng);
        let mut wire = Vec::with_capacity(bytes.len() + OVERHEAD);
        wire.extend_from_slice(&nonce);
        wire.extend_from_slice(bytes);
        let tag = self
            .cipher
            .encrypt_in_place_detached(&nonce, key.as_bytes(), &mut wire[NONCE..])
            .map_err(|_| anyhow!("encryption failed"))?;
        wire.extend_from_slice(&tag);
        Ok(wire)
    }
    pub fn put(&self, key: &str, bytes: &[u8]) -> Result<()> {
        ensure!(
            valid(key) && bytes.len() <= MAX_OBJECT,
            "invalid object key or size"
        );
        let reusable = key.starts_with("blocks/");
        match &*self.backend {
            Backend::Local(dir) => {
                let (folder, name) = key.rsplit_once('/').unwrap_or((".", key));
                let parent = dir.path()?.join(folder);
                if folder != "."
                    && let Err(err) = mkdirat(&dir.root, folder, Mode::RWXU)
                    && err != rustix::io::Errno::EXIST
                {
                    return Err(std::io::Error::from(err).into());
                }
                let fd = dir.read(folder)?;
                let existed = if reusable && parent.join(name).try_exists()? {
                    true
                } else {
                    let mut temp = tempfile::NamedTempFile::new_in(&parent)?;
                    temp.write_all(&self.seal(key, bytes)?)?;
                    temp.as_file().sync_all()?;
                    let staged = temp.path().file_name().context("missing staged name")?;
                    match linkat(&fd, staged, &fd, name, AtFlags::empty())
                        .map_err(std::io::Error::from)
                    {
                        Ok(()) => false,
                        Err(e) if reusable && e.kind() == std::io::ErrorKind::AlreadyExists => true,
                        Err(e) => return Err(e).with_context(|| format!("publishing {key}")),
                    }
                };
                if existed {
                    ensure!(self.get(key)? == bytes, "conflicting block {key}");
                }
                dir.confirm(&fd)?;
            }
            Backend::Remote(s3) => {
                if let Err(e) = s3.request(key, Some(&self.seal(key, bytes)?))
                    && (!reusable || !self.get(key).is_ok_and(|stored| stored == bytes))
                {
                    return Err(e);
                }
            }
        }
        Ok(())
    }

    pub fn get(&self, key: &str) -> Result<Vec<u8>> {
        ensure!(valid(key), "invalid object key");
        let wire = match &*self.backend {
            Backend::Local(dir) => {
                let mut buf = Vec::new();
                dir.read(key)
                    .with_context(|| format!("opening {key}"))?
                    .take(MAX_WIRE as u64 + 1)
                    .read_to_end(&mut buf)?;
                buf
            }
            Backend::Remote(s3) => s3.request(key, None)?,
        };
        self.unseal(key, wire)
    }

    pub fn unseal(&self, key: &str, mut wire: Vec<u8>) -> Result<Vec<u8>> {
        ensure!(
            (OVERHEAD..=MAX_WIRE).contains(&wire.len()),
            "invalid encrypted object size for {key}"
        );
        let nonce = Nonce::clone_from_slice(&wire[..NONCE]);
        wire.drain(..NONCE);
        self.cipher
            .decrypt_in_place(&nonce, key.as_bytes(), &mut wire)
            .map_err(|_| anyhow!("authentication failed for {key}"))?;
        Ok(wire)
    }

    pub fn confirm_directory(&self, folder: &str) -> Result<()> {
        if let Backend::Local(dir) = &*self.backend {
            dir.confirm(&dir.read(folder)?)?;
        }
        Ok(())
    }

    pub fn confirm_store(&self) -> Result<()> {
        self.get("identity")
            .context("store unavailable or not initialized")?;
        Ok(())
    }

    pub fn computers(&self) -> Result<Vec<String>> {
        let mut names = self
            .list("", false)?
            .into_iter()
            .filter_map(|path| {
                let name = path.strip_prefix("env-")?;
                crate::session::valid(name).ok()?;
                Some(name.to_owned())
            })
            .collect::<Vec<_>>();
        names.sort_unstable();
        Ok(names)
    }
    pub fn first(&self, dir: &str) -> Result<Option<String>> {
        Ok(self.list(dir, true)?.into_iter().min())
    }
    fn list(&self, directory: &str, first: bool) -> Result<Vec<String>> {
        Ok(match &*self.backend {
            Backend::Remote(s3) => s3.list(directory, first)?,
            Backend::Local(dir) => {
                let path = dir.path()?.join(directory);
                if !path.try_exists()? {
                    return Ok(Vec::new());
                }
                let mut keys = Vec::new();
                for f in fs::read_dir(path)? {
                    let f = f?;
                    let key = f.file_name().to_string_lossy().into_owned();
                    let kind = f.file_type()?;
                    if directory.is_empty() {
                        if !kind.is_dir() || !key.starts_with("env-") || self.first(&key)?.is_none()
                        {
                            continue;
                        }
                    } else if !kind.is_file() || key.starts_with('.') {
                        continue;
                    }
                    if !first || keys.is_empty() {
                        keys.push(key);
                    } else if key < keys[0] {
                        keys[0] = key;
                    }
                }
                keys
            }
        })
    }
}

struct S3 {
    bucket_url: String,
    prefix: String,
    region: String,
    access: String,
    secret: String,
}

impl S3 {
    fn open(target: &str) -> Result<Self> {
        ensure!(valid(target), "invalid S3 bucket or prefix");
        let (bucket, prefix) = target.split_once('/').unwrap_or((target, ""));
        let endpoint = setting("AWS_ENDPOINT_URL_S3")?;
        let endpoint = endpoint.trim_end_matches('/');
        let (scheme, host) = endpoint.split_once("://").context("invalid S3 endpoint")?;
        let local = matches!(host.split(':').next(), Some("localhost" | "127.0.0.1"));
        ensure!(
            !host.is_empty()
                && host
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || b".-:".contains(&c))
                && (scheme == "https" || scheme == "http" && local),
            "use an HTTPS S3 endpoint or HTTP localhost"
        );
        Ok(Self {
            bucket_url: format!("{endpoint}/{bucket}/"),
            prefix: if prefix.is_empty() {
                String::new()
            } else {
                format!("{prefix}/")
            },
            region: setting("AWS_REGION")?,
            access: setting("AWS_ACCESS_KEY_ID")?,
            secret: setting("AWS_SECRET_ACCESS_KEY")?,
        })
    }

    fn request(&self, key: &str, put: Option<&[u8]>) -> Result<Vec<u8>> {
        let block = key.starts_with("blocks/") || key.starts_with("pages/");
        let confirm = key.starts_with("env-") || block;
        let started = std::time::Instant::now();
        let mut attempt = 0;
        loop {
            let result = self.transfer(key, put);
            let retry = match &result {
                Ok((412, _)) if confirm && attempt > 0 && put.is_some() => {
                    let (status, body) = self.transfer(key, None)?;
                    ensure!(
                        status == 200 && Some(body.as_slice()) == put,
                        "unconfirmed upload {key}"
                    );
                    return Ok(Vec::new());
                }
                Ok((429 | 500..=599, _)) => true,
                Ok(_) => false,
                Err(_) if confirm && put.is_some() => true,
                Err(e) => e
                    .downcast_ref::<curl::Error>()
                    .is_some_and(|e| matches!(e.code(), 6 | 7 | 18 | 28 | 35 | 52 | 55 | 56 | 92)),
            };
            if !retry
                || started.elapsed() >= Duration::from_secs(60)
                || attempt >= if block && put.is_none() { 16 } else { 3 }
                || (!confirm && put.is_some())
            {
                let (status, body) = result?;
                ensure!(status == 200, "S3 {key}: HTTP {status}");
                return Ok(body);
            }
            std::thread::sleep(Duration::from_millis(100 << attempt.min(6)));
            attempt += 1;
        }
    }

    fn transfer(&self, key: &str, put: Option<&[u8]>) -> Result<(u32, Vec<u8>)> {
        thread_local! { static CLIENT: RefCell<Easy> = RefCell::new(Easy::new()); }
        CLIENT.with_borrow_mut(|client| {
            client.reset();
            let prefix = if key.starts_with('?') {
                ""
            } else {
                &self.prefix
            };
            client.url(&format!("{}{prefix}{key}", self.bucket_url))?;
            client.aws_sigv4(&format!("aws:amz:{}:s3", self.region))?;
            client.username(&self.access)?;
            client.password(&self.secret)?;
            client.connect_timeout(Duration::from_secs(8))?;
            client.timeout(Duration::from_secs(60))?;
            if put.is_none() {
                client.low_speed_limit(1024)?;
                client.low_speed_time(Duration::from_secs(15))?;
            }
            let mut headers = List::new();
            headers.append(&format!(
                "x-amz-content-sha256: {:x}",
                Sha256::digest(put.unwrap_or_default())
            ))?;
            if let Ok(token) = env::var("AWS_SESSION_TOKEN") {
                headers.append(&format!("x-amz-security-token: {token}"))?;
            }
            if let Some(data) = put {
                headers.append("If-None-Match: *")?;
                headers.append("Expect:")?;
                client.upload(true)?;
                client.in_filesize(data.len() as u64)?;
            }
            client.http_headers(headers)?;
            let mut body = Vec::new();
            let sent = {
                let mut src = put.unwrap_or_default();
                let mut req = client.transfer();
                req.read_function(|buf| src.read(buf).map_err(|_| curl::easy::ReadError::Abort))?;
                req.write_function(|chunk| {
                    if body.len() + chunk.len() > MAX_WIRE {
                        return Ok(0);
                    }
                    body.extend_from_slice(chunk);
                    Ok(chunk.len())
                })?;
                req.perform()
            };
            if let Err(e) = sent {
                *client = Easy::new();
                return Err(e).context("S3 transfer");
            }
            let status = client.response_code()?;
            Ok((status, body))
        })
    }

    fn list(&self, directory: &str, first: bool) -> Result<Vec<String>> {
        #[derive(Deserialize)]
        #[serde(rename_all = "PascalCase")]
        struct Page {
            is_truncated: bool,
            encoding_type: Option<String>,
            next_continuation_token: Option<String>,
            #[serde(default)]
            contents: Vec<Item>,
            #[serde(default)]
            common_prefixes: Vec<Item>,
        }
        #[derive(Deserialize)]
        struct Item {
            #[serde(rename = "Key", alias = "Prefix")]
            key: String,
        }
        let prefix = if directory.is_empty() {
            self.prefix.clone()
        } else {
            format!("{}{directory}/", self.prefix)
        };
        let mut enc = Easy::new();
        let limit = if first {
            "max-keys=1&"
        } else if directory.is_empty() {
            "delimiter=%2F&"
        } else {
            ""
        };
        let tail = format!(
            "list-type=2&{limit}prefix={}",
            enc.url_encode(prefix.as_bytes())
        );
        let mut query = format!("?{tail}");
        let mut keys = Vec::new();
        loop {
            let page: Page = quick_xml::de::from_reader(self.request(&query, None)?.as_slice())?;
            let items = if directory.is_empty() {
                page.common_prefixes
            } else {
                page.contents
            };
            for item in items {
                let key = match page.encoding_type.as_deref() {
                    None => item.key,
                    Some("url") => String::from_utf8(enc.url_decode(&item.key))?,
                    Some(other) => anyhow::bail!("unsupported S3 key encoding {other}"),
                };
                let key = key.strip_prefix(&prefix).context("unexpected S3 prefix")?;
                let key = if directory.is_empty() {
                    key.strip_suffix('/').context("invalid S3 folder")?
                } else {
                    key
                };
                keys.push(key.to_owned());
            }
            if first || !page.is_truncated {
                return Ok(keys);
            }
            let next = page
                .next_continuation_token
                .context("missing S3 continuation token")?;
            let url = format!(
                "?continuation-token={}&{tail}",
                enc.url_encode(next.as_bytes())
            );
            ensure!(url != query, "repeated S3 continuation token");
            query = url;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn dirty_writes_cannot_follow_a_replaced_store() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let root = dir.path().join("store");
        fs::create_dir(&root)?;
        let store = Store::local_test(&root);
        store.put("env-dev/3", b"first")?;
        fs::rename(&root, dir.path().join("retained"))?;
        assert!(store.put("env-dev/2", b"lost").is_err());
        assert!(!root.exists());
        fs::create_dir(&root)?;
        let other = Store::local_test(&root);
        other.put("env-dev/3", b"other")?;
        assert!(store.put("env-dev/2", b"lost").is_err());
        assert!(other.get("env-dev/2").is_err());
        store.discard_delta("env-dev/3");
        assert_eq!(other.get("env-dev/3")?, b"other");
        Ok(())
    }

    #[test]
    fn published_objects_are_immutable_and_bound_to_key_and_name() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let mut store = Store::local_test(dir.path());
        let name = "saves/a";
        store.put(name, b"original")?;
        ensure!(store.put(name, b"replacement").is_err());
        assert_eq!(store.get(name)?, b"original");
        let path = dir.path().join(name);
        fs::copy(&path, dir.path().join("saves/b"))?;
        assert!(store.get("saves/b").is_err());
        let mut changed = fs::read(path)?;
        changed[NONCE] ^= 1;
        fs::write(dir.path().join(name), changed)?;
        assert!(store.get(name).is_err());
        fs::copy(dir.path().join("saves/b"), dir.path().join(name))?;
        store.cipher = Arc::new(Aes256Gcm::new(&[2; 32].into()));
        assert!(store.get(name).is_err());
        Ok(())
    }
    #[test]
    fn s3_retries_reads_and_checks_ambiguous_block_writes() -> Result<()> {
        use std::{io::BufRead, net::TcpListener};
        let listener = TcpListener::bind("127.0.0.1:0")?;
        let s3 = S3 {
            bucket_url: format!("http://{}/bucket/", listener.local_addr()?),
            prefix: "trial/".into(),
            region: "test".into(),
            access: "sample".into(),
            secret: "sample".into(),
        };
        let server = std::thread::spawn(move || -> Result<()> {
            let (stalled, _) = listener.accept()?;
            let mut reuse = None;
            for (method, status, body) in [
                ("GET", 503, ""),
                ("GET", 200, "data"),
                ("PUT", 503, ""),
                ("PUT", 412, ""),
                ("GET", 200, "data"),
                ("PUT", 503, ""),
                ("PUT", 503, ""),
                ("PUT", 412, ""),
                ("GET", 200, "data"),
                ("PUT", 503, ""),
                ("PUT", 412, ""),
                ("GET", 200, "else"),
                (
                    "GET",
                    200,
                    "<ListBucketResult><IsTruncated>true</IsTruncated><Contents><Key>trial/env-job/01</Key></Contents></ListBucketResult>",
                ),
                ("PUT", 503, ""),
                ("PUT", 412, ""),
                ("GET", 200, "data"),
                (
                    "GET",
                    200,
                    "<ListBucketResult><EncodingType>url</EncodingType><IsTruncated>false</IsTruncated><Contents><Key>trial%2Fenv-job%2F00</Key></Contents></ListBucketResult>",
                ),
                (
                    "GET",
                    200,
                    "<ListBucketResult><IsTruncated>true</IsTruncated><NextContinuationToken>a+b</NextContinuationToken><CommonPrefixes><Prefix>trial/env-dev/</Prefix></CommonPrefixes></ListBucketResult>",
                ),
                (
                    "GET",
                    200,
                    "<ListBucketResult><EncodingType>url</EncodingType><IsTruncated>false</IsTruncated><CommonPrefixes><Prefix>trial%2Fblocks%2F</Prefix></CommonPrefixes></ListBucketResult>",
                ),
                ("PUT", 0, ""),
                ("PUT", 412, ""),
                ("GET", 200, "data"),
            ] {
                let mut socket = match reuse.take() {
                    Some(socket) => socket,
                    None => listener.accept()?.0,
                };
                if socket.peek(&mut [0])? == 0 {
                    socket = listener.accept()?.0;
                }
                let mut reader = std::io::BufReader::new(&socket);
                let mut headers = String::new();
                while !headers.ends_with("\r\n\r\n") {
                    ensure!(reader.read_line(&mut headers)? > 0);
                }
                if body.contains("trial%2Fblocks") {
                    ensure!(headers.starts_with("GET /bucket/?continuation-token=a%2Bb&list-type=2&delimiter=%2F&prefix=trial%2F "));
                } else if body.contains("<CommonPrefixes>") {
                    ensure!(
                        headers
                            .starts_with("GET /bucket/?list-type=2&delimiter=%2F&prefix=trial%2F ")
                    );
                } else if body.starts_with("<ListBucketResult>") {
                    ensure!(headers.starts_with(
                        "GET /bucket/?list-type=2&max-keys=1&prefix=trial%2Fenv-job%2F "
                    ));
                } else {
                    ensure!(headers.starts_with(&format!("{method} /bucket/trial/")));
                }
                if method == "PUT" {
                    ensure!(headers.to_ascii_lowercase().contains("if-none-match: *"));
                    let mut data = [0; 4];
                    reader.read_exact(&mut data)?;
                    ensure!(&data == b"data");
                }
                if status == 0 {
                    continue;
                }
                let persistent = body.contains("<EncodingType>");
                let connection = if persistent { "keep-alive" } else { "close" };
                write!(
                    socket,
                    "HTTP/1.1 {status} test\r\nConnection: {connection}\r\nContent-Length: {}\r\n\r\n{body}",
                    body.len()
                )?;
                if persistent {
                    reuse = Some(socket);
                }
            }
            drop(stalled);
            Ok(())
        });
        assert_eq!(s3.request("blocks/test", None)?, b"data");
        s3.request("blocks/test", Some(b"data"))?;
        assert!(s3.request("saves/name", Some(b"data")).is_err());
        s3.request("env-wake/a", Some(b"data"))?;
        assert!(s3.request("env-wake/b", Some(b"data")).is_err());
        assert_eq!(s3.list("env-job", true)?, ["01"]);
        s3.request("env-job/00", Some(b"data"))?;
        assert_eq!(s3.list("env-job", true)?, ["00"]);
        assert_eq!(s3.list("", false)?, ["env-dev", "blocks"]);
        s3.request("env-job/next", Some(b"data"))?;
        server.join().unwrap()
    }
}
