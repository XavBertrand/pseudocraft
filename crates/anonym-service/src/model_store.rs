//! Installs pinned model files: each has a fixed address, size and SHA-256.
//! A download goes to a `.part` file, resumes where the server agrees to, and a
//! file takes its name only once the whole of it matches. No request carries
//! anything about a document, a case or this computer.
use crate::files;
use rustls::pki_types::CertificateDer;
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File, TryLockError},
    io::{self, Read, Seek, SeekFrom, Write},
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};

/// One file of a pack, as the manifest built into the application pins it.
#[derive(Clone, Copy)]
pub struct Asset<'a> {
    pub name: &'a str,
    pub bytes: u64,
    pub sha256: &'a str,
    pub url: &'a str,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    /// A file is absent and no download was asked for.
    Missing,
    /// This version does not say where to fetch the pack from.
    Unpublished,
    /// Another installation is writing in this folder.
    Busy,
    Cancelled,
    /// The server could not be reached, refused, or cut the transfer. What was
    /// received is kept for the next attempt.
    Network,
    /// What was received is not the pinned file.
    Integrity,
    DiskFull,
    Local,
}

/// Where a download may go.
#[derive(Clone, Copy)]
pub struct Origin {
    https_only: bool,
    host: fn(&str) -> bool,
}

/// The release pages and file servers of GitHub and Hugging Face.
pub const PUBLIC: Origin = Origin {
    https_only: true,
    host: public_host,
};

fn public_host(host: &str) -> bool {
    matches!(
        host,
        "github.com"
            | "objects.githubusercontent.com"
            | "release-assets.githubusercontent.com"
            | "huggingface.co"
    ) || host.ends_with(".huggingface.co")
        || host.ends_with(".hf.co")
}

const REDIRECTS: usize = 5;

/// How a published build reaches the network: the proxy variables, and public
/// roots with the computer's own, so that a managed workstation's proxy is
/// trusted. Also used by the application's update. It reads the computer's
/// certificate store: not for the interface thread.
pub fn agent_builder() -> ureq::AgentBuilder {
    let tls = rustls::ClientConfig::builder()
        .with_root_certificates(roots(rustls_native_certs::load_native_certs().certs))
        .with_no_client_auth();
    ureq::AgentBuilder::new()
        .try_proxy_from_env(true)
        .tls_config(Arc::new(tls))
}

/// What cannot be loaded or read of the computer's certificates is left out:
/// the public roots are always there.
fn roots(computer: Vec<CertificateDer<'static>>) -> rustls::RootCertStore {
    let mut roots = rustls::RootCertStore::empty();
    roots.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
    roots.add_parsable_certificates(computer);
    roots
}

impl Origin {
    fn allows(self, url: &str) -> bool {
        let rest = url
            .strip_prefix("https://")
            .or_else(|| (!self.https_only).then(|| url.strip_prefix("http://"))?);
        let Some(rest) = rest else {
            return false;
        };
        let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
        // No credentials, and no port but the protocol's own on a public host.
        if authority.contains('@') {
            return false;
        }
        let host = match authority.split_once(':') {
            Some((host, _)) if !self.https_only => host,
            Some(_) => return false,
            None => authority,
        };
        (self.host)(host)
    }

    fn agent(self) -> ureq::Agent {
        // No limit on the whole transfer: a large file on a slow line takes what
        // it takes. A silent connection ends.
        agent_builder()
            .https_only(self.https_only)
            .redirects(0)
            .timeout_connect(Duration::from_secs(15))
            .timeout_read(Duration::from_secs(30))
            .timeout_write(Duration::from_secs(30))
            .build()
    }

    /// Follows redirects itself, to check each address.
    fn get(
        self,
        agent: &ureq::Agent,
        url: &str,
        from: u64,
    ) -> Result<Option<ureq::Response>, Error> {
        let mut url = url.to_owned();
        for _ in 0..=REDIRECTS {
            if !self.allows(&url) {
                return Err(Error::Network);
            }
            let mut request = agent.get(&url).set("Accept-Encoding", "identity");
            if from > 0 {
                request = request.set("Range", &format!("bytes={from}-"));
            }
            let response = match request.call() {
                Ok(response) => response,
                // The part held is not one this server can go on from.
                Err(ureq::Error::Status(416, _)) if from > 0 => return Ok(None),
                Err(_) => return Err(Error::Network),
            };
            if !(300..400).contains(&response.status()) {
                return Ok(Some(response));
            }
            let next = response.header("Location").ok_or(Error::Network)?;
            url = match next.strip_prefix('/') {
                Some(path) if !path.starts_with('/') => {
                    let after = url.find("://").map_or(0, |at| at + 3);
                    let end = url[after..].find('/').map_or(url.len(), |at| after + at);
                    format!("{}/{path}", &url[..end])
                }
                _ => next.to_owned(),
            };
        }
        Err(Error::Network)
    }
}

/// Whether `path` holds exactly the pinned file.
pub fn valid(path: &Path, asset: Asset<'_>) -> Result<bool, Error> {
    match fs::symlink_metadata(path) {
        Ok(meta) if meta.is_file() => {
            files::validate_local(path, false).map_err(|_| Error::Local)?;
            let file = files::open_read(path).map_err(|_| Error::Local)?;
            if file.metadata().map_err(|_| Error::Local)?.len() != asset.bytes {
                return Ok(false);
            }
            let mut hash = Sha256::new();
            let n =
                io::copy(&mut file.take(asset.bytes + 1), &mut hash).map_err(|_| Error::Local)?;
            Ok(n == asset.bytes && format!("{:x}", hash.finalize()) == asset.sha256)
        }
        Ok(_) => Err(Error::Local),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(_) => Err(Error::Local),
    }
}

/// The partial file of one pinned content from one address: another revision
/// never goes on from it.
fn part(dir: &Path, asset: Asset<'_>) -> PathBuf {
    let identity = format!(
        "{:x}",
        Sha256::digest(format!("{}\n{}", asset.url, asset.sha256))
    );
    dir.join(format!("{}.{}.part", asset.name, &identity[..16]))
}

/// The bytes of this pack already on disk, to show before and during an
/// installation. Sizes only: nothing is verified here.
pub fn received(dir: &Path, assets: &[Asset<'_>]) -> u64 {
    let length = |path: PathBuf| {
        fs::symlink_metadata(path)
            .ok()
            .filter(|meta| meta.is_file())
            .map(|meta| meta.len())
    };
    assets
        .iter()
        .map(|&asset| match length(dir.join(asset.name)) {
            Some(n) if n == asset.bytes => n,
            _ => length(part(dir, asset)).map_or(0, |n| n.min(asset.bytes)),
        })
        .sum()
}

/// Whether a transfer of one of these files was left half way.
pub fn interrupted(dir: &Path, assets: &[Asset<'_>]) -> bool {
    assets
        .iter()
        .any(|&asset| fs::symlink_metadata(part(dir, asset)).is_ok_and(|meta| meta.is_file()))
}

/// The partial files of another content or address under these names: an older
/// revision left them and nothing will ever finish them.
fn stale(dir: &Path, assets: &[Asset<'_>]) -> Vec<PathBuf> {
    let Ok(entries) = fs::read_dir(dir) else {
        return Vec::new();
    };
    entries
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| {
            let Some(name) = path.file_name().and_then(|name| name.to_str()) else {
                return false;
            };
            assets.iter().any(|&asset| {
                name.strip_prefix(asset.name)
                    .and_then(|rest| rest.strip_prefix('.'))
                    .and_then(|rest| rest.strip_suffix(".part"))
                    .is_some_and(|identity| {
                        identity.len() == 16 && identity.bytes().all(|b| b.is_ascii_hexdigit())
                    })
                    && *path != part(dir, asset)
            })
        })
        .collect()
}

/// A locked file, unlocked when dropped and not when the last descriptor
/// closes: a program which another thread is starting holds a copy of it for a
/// moment, and the next installation would be told the pack is busy.
pub struct FileLock(File);

impl FileLock {
    /// Takes a file already locked, to release it for certain.
    pub fn holding(file: File) -> Self {
        Self(file)
    }
}

impl Drop for FileLock {
    fn drop(&mut self) {
        // A failure leaves the release to the close which follows.
        let _ = self.0.unlock();
    }
}

/// The lock of an installation. It is also freed when the process ends, however
/// it ends.
fn lock(dir: &Path, name: &str) -> Result<FileLock, Error> {
    let path = dir.join(name);
    files::validate_local(&path, true).map_err(|_| Error::Local)?;
    let file = File::options()
        .write(true)
        .create(true)
        .truncate(false)
        .open(path)
        .map_err(|_| Error::Local)?;
    match file.try_lock() {
        Ok(()) => Ok(FileLock(file)),
        Err(TryLockError::WouldBlock) => Err(Error::Busy),
        Err(TryLockError::Error(_)) => Err(Error::Local),
    }
}

fn written(error: &io::Error) -> Error {
    if matches!(
        error.kind(),
        io::ErrorKind::StorageFull | io::ErrorKind::QuotaExceeded
    ) {
        Error::DiskFull
    } else {
        Error::Local
    }
}

/// One installation: where it writes and what it may do.
pub struct Install<'a> {
    pub dir: &'a Path,
    /// The name of the lock file of this pack, in `dir`.
    pub lock: &'a str,
    /// A folder which may already hold some of the files: copied, never moved.
    pub previous: Option<&'a Path>,
    pub origin: Origin,
}

impl Install<'_> {
    /// Makes every file of `assets` present and verified. Nothing is fetched
    /// unless `allowed`, which is asked again while a transfer runs, so that it
    /// also cancels. `progress` counts the bytes of the files being fetched.
    ///
    /// No file takes its name before all of them are verified.
    pub fn run(
        &self,
        assets: &[Asset<'_>],
        allowed: impl Fn() -> bool,
        mut progress: impl FnMut(u64, u64),
    ) -> Result<(), Error> {
        files::validate_local(self.dir, false).map_err(|_| Error::Local)?;
        self.discard_stale(assets);
        if self.absent(assets)?.is_empty() {
            return Ok(());
        }
        let previous = self
            .previous
            .filter(|path| files::validate_local(path, false).is_ok());
        // Without permission to fetch, only a local copy can complete the pack.
        if !allowed()
            && self.absent(assets)?.iter().any(|&asset| {
                previous.is_none_or(|old| valid(&old.join(asset.name), asset) != Ok(true))
            })
        {
            // A file which is there and wrong is not one which is absent.
            let damaged = self.absent(assets)?.iter().any(|asset| {
                fs::symlink_metadata(self.dir.join(asset.name)).is_ok_and(|meta| meta.is_file())
            });
            return Err(if damaged {
                Error::Integrity
            } else {
                Error::Missing
            });
        }
        let _lock = lock(self.dir, self.lock)?;
        // Another installation may have just finished.
        let absent = self.absent(assets)?;
        let total = absent.iter().map(|asset| asset.bytes).sum();
        let mut done = 0;
        let agent = std::cell::OnceCell::new();
        for &asset in &absent {
            let part = part(self.dir, asset);
            let copy = previous
                .map(|old| old.join(asset.name))
                .filter(|path| valid(path, asset) == Ok(true));
            if let Some(local) = copy {
                files::validate_local(&part, true).map_err(|_| Error::Local)?;
                fs::copy(local, &part).map_err(|error| written(&error))?;
                if valid(&part, asset)? {
                    done += asset.bytes;
                    continue;
                }
            }
            if !allowed() {
                return Err(Error::Missing);
            }
            let agent = agent.get_or_init(|| self.origin.agent());
            self.fetch(agent, asset, &part, &allowed, |n| progress(done + n, total))?;
            done += asset.bytes;
        }
        for asset in absent {
            let path = self.dir.join(asset.name);
            files::validate_local(&path, true).map_err(|_| Error::Local)?;
            fs::rename(part(self.dir, asset), path).map_err(|error| written(&error))?;
        }
        Ok(())
    }

    /// Only under the lock of the pack: a running installation keeps its own.
    fn discard_stale(&self, assets: &[Asset<'_>]) {
        let old = stale(self.dir, assets);
        if !old.is_empty()
            && let Ok(_lock) = lock(self.dir, self.lock)
        {
            for path in old {
                // Left for the next time if it cannot go now.
                let _ = fs::remove_file(path);
            }
        }
    }

    fn absent<'a>(&self, assets: &[Asset<'a>]) -> Result<Vec<Asset<'a>>, Error> {
        let mut absent = Vec::new();
        for &asset in assets {
            if !valid(&self.dir.join(asset.name), asset)? {
                absent.push(asset);
            }
        }
        Ok(absent)
    }

    /// Brings `part` to the whole pinned file.
    fn fetch(
        &self,
        agent: &ureq::Agent,
        asset: Asset<'_>,
        part: &Path,
        allowed: &impl Fn() -> bool,
        mut progress: impl FnMut(u64),
    ) -> Result<(), Error> {
        files::validate_local(part, true).map_err(|_| Error::Local)?;
        let mut file = File::options()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(part)
            .map_err(|error| written(&error))?;
        let mut held = file.metadata().map_err(|_| Error::Local)?.len();
        if held > asset.bytes {
            held = 0;
        }
        let mut hash = Sha256::new();
        io::copy(&mut (&file).take(held), &mut hash).map_err(|_| Error::Local)?;
        if held == asset.bytes {
            if format!("{:x}", hash.clone().finalize()) == asset.sha256 {
                return Ok(());
            }
            held = 0;
        }
        let response = match self.origin.get(agent, asset.url, held)? {
            // Only the exact range asked for goes on from what is held.
            Some(response)
                if held > 0
                    && response.status() == 206
                    && response.header("Content-Range")
                        == Some(&format!("bytes {held}-{}/{}", asset.bytes - 1, asset.bytes)) =>
            {
                response
            }
            Some(response) if response.status() == 200 => {
                held = 0;
                response
            }
            _ if held > 0 => {
                held = 0;
                self.origin
                    .get(agent, asset.url, 0)?
                    .filter(|response| response.status() == 200)
                    .ok_or(Error::Network)?
            }
            _ => return Err(Error::Network),
        };
        if held == 0 {
            hash = Sha256::new();
        }
        file.set_len(held).map_err(|error| written(&error))?;
        file.seek(SeekFrom::Start(held)).map_err(|_| Error::Local)?;
        let mut body = response.into_reader().take(asset.bytes - held + 1);
        let mut buffer = vec![0; 128 * 1024];
        progress(held);
        loop {
            if !allowed() {
                return Err(Error::Cancelled);
            }
            let n = body.read(&mut buffer).map_err(|_| Error::Network)?;
            if n == 0 {
                break;
            }
            held += n as u64;
            if held > asset.bytes {
                drop(file);
                let _ = fs::remove_file(part);
                return Err(Error::Integrity);
            }
            file.write_all(&buffer[..n])
                .map_err(|error| written(&error))?;
            hash.update(&buffer[..n]);
            progress(held);
        }
        if held < asset.bytes {
            return Err(Error::Network);
        }
        file.sync_all().map_err(|error| written(&error))?;
        if format!("{:x}", hash.finalize()) != asset.sha256 {
            drop(file);
            let _ = fs::remove_file(part);
            return Err(Error::Integrity);
        }
        Ok(())
    }
}

#[cfg(test)]
#[path = "model_store_tests.rs"]
pub(crate) mod tests;
