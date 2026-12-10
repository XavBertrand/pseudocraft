use super::{Error, files::validate_local};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File},
    io::{self, BufReader, Read, Seek, Write},
    path::{Path, PathBuf},
    time::Duration,
};
use tempfile::NamedTempFile;

const MODEL_FILES: [&str; 2] = ["model.onnx", "tokenizer.json"];

#[derive(Deserialize)]
struct Release<'a> {
    repository: &'a str,
    tag: &'a str,
    file: &'a str,
    bytes: u64,
    sha256: &'a str,
}

pub(super) fn directory(model: &str) -> Result<PathBuf, Error> {
    let mut cache = dirs::home_dir().ok_or(Error::ModelCache)?;
    validate_local(&cache, false).map_err(|_| Error::ModelCache)?;
    for part in [".pseudocraft", "models", model] {
        cache.push(part);
        match fs::create_dir(&cache) {
            Ok(()) => {}
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
            Err(_) => return Err(Error::ModelCache),
        }
        validate_local(&cache, false).map_err(|_| Error::ModelCache)?;
        if !cache.is_dir() {
            return Err(Error::ModelCache);
        }
    }
    Ok(cache)
}

pub(super) fn prepare(
    active: impl Fn() -> bool,
    progress: impl FnMut(u64, u64),
) -> Result<PathBuf, Error> {
    let cache = directory("gliner")?;
    let _lock = lock(&cache)?;
    let release = pinned_release();
    ensure_cached(
        &cache,
        &pinned_files(),
        &release,
        || {
            if active() {
                download(&release).map(|reader| CancelledRead {
                    reader,
                    active: &active,
                })
            } else {
                Err(Error::ModelMissing)
            }
        },
        progress,
    )?;
    Ok(cache)
}

/// A local GLiNER pack is the shipped pinned ZIP, not a user-provided manifest
/// or an arbitrary model. Validate it even if the current cache is ready.
pub(super) fn import_pack(path: &Path) -> Result<PathBuf, Error> {
    validate_local(path, false).map_err(|_| Error::ModelCache)?;
    let source = File::open(path).map_err(|_| Error::ModelCache)?;
    let release = pinned_release();
    if !source
        .metadata()
        .is_ok_and(|m| m.is_file() && m.len() == release.bytes)
    {
        return Err(Error::ModelInvalid);
    }
    let cache = directory("gliner")?;
    let _lock = lock(&cache)?;
    install_archive(&cache, &pinned_files(), &release, || Ok(source), |_, _| {})?;
    Ok(cache)
}

// A second PseudoCraft instance must check the cache after the first installer finishes.
pub(super) fn lock(cache: &Path) -> Result<File, Error> {
    lock_named(cache, ".install.lock")
}

pub(super) fn lock_named(cache: &Path, filename: &str) -> Result<File, Error> {
    let path = cache.join(filename);
    validate_local(&path, true).map_err(|_| Error::ModelCache)?;
    let file = File::options()
        .write(true)
        .create(true)
        .truncate(false)
        .open(path)
        .map_err(|_| Error::ModelCache)?;
    file.lock().map_err(|_| Error::ModelCache)?;
    Ok(file)
}

fn pinned_release() -> Release<'static> {
    serde_json::from_str(include_str!("../../../../../tools/m3b/model-release.json"))
        .expect("embedded GLiNER release manifest")
}

fn pinned_files() -> [(&'static str, &'static str); 2] {
    let hashes = include_str!("../../../../../tools/m2/local-model.sha256");
    MODEL_FILES.map(|name| {
        let hash = hashes
            .lines()
            .filter_map(|line| line.split_once("  "))
            .find_map(|(hash, file)| (file == name).then_some(hash))
            .expect("embedded GLiNER file checksums");
        (name, hash)
    })
}

fn download(release: &Release<'_>) -> Result<impl Read, Error> {
    let url = format!(
        "https://github.com/{}/releases/download/{}/{}",
        release.repository, release.tag, release.file
    );
    let response = ureq::AgentBuilder::new()
        .https_only(true)
        .timeout_connect(Duration::from_secs(15))
        .timeout_read(Duration::from_secs(30))
        .build()
        .get(&url)
        .set("Accept-Encoding", "identity")
        .call()
        .map_err(|_| Error::ModelDownload)?;
    Ok(response.into_reader())
}

fn needs_repair(path: &Path, expected: &str, max_bytes: u64) -> Result<bool, Error> {
    match fs::symlink_metadata(path) {
        Ok(metadata) if metadata.is_file() => {
            validate_local(path, false).map_err(|_| Error::ModelCache)?;
            let file = File::open(path).map_err(|_| Error::ModelCache)?;
            if !file
                .metadata()
                .is_ok_and(|m| m.is_file() && m.len() <= max_bytes)
            {
                return Ok(true);
            }
            let mut digest = Sha256::new();
            let bytes = io::copy(&mut BufReader::new(file).take(max_bytes + 1), &mut digest)
                .map_err(|_| Error::ModelCache)?;
            Ok(bytes > max_bytes || format!("{:x}", digest.finalize()) != expected)
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(true),
        _ => Err(Error::ModelCache),
    }
}

fn ensure_cached<R: Read>(
    cache: &Path,
    files: &[(&str, &str)],
    release: &Release<'_>,
    fetch: impl FnOnce() -> Result<R, Error>,
    progress: impl FnMut(u64, u64),
) -> Result<(), Error> {
    let mut repair = Vec::new();
    for &(name, hash) in files {
        if needs_repair(&cache.join(name), hash, release.bytes)? {
            repair.push((name, hash));
        }
    }
    if repair.is_empty() {
        return Ok(());
    }

    install_archive(cache, &repair, release, fetch, progress)
}

fn install_archive<R: Read>(
    cache: &Path,
    files: &[(&str, &str)],
    release: &Release<'_>,
    fetch: impl FnOnce() -> Result<R, Error>,
    mut progress: impl FnMut(u64, u64),
) -> Result<(), Error> {
    let mut archive = tempfile::tempfile_in(cache).map_err(|_| Error::ModelCache)?;
    progress(0, release.bytes);
    let mut reader = fetch()?.take(release.bytes + 1);
    let mut received = 0;
    let mut digest = Sha256::new();
    let mut buffer = vec![0; 128 * 1024];
    loop {
        let read = reader.read(&mut buffer).map_err(|_| Error::ModelDownload)?;
        if read == 0 {
            break;
        }
        received += read as u64;
        if received > release.bytes {
            return Err(Error::ModelInvalid);
        }
        let chunk = &buffer[..read];
        archive.write_all(chunk).map_err(|_| Error::ModelCache)?;
        digest.update(chunk);
        progress(received, release.bytes);
    }
    if received != release.bytes || format!("{:x}", digest.finalize()) != release.sha256 {
        return Err(Error::ModelInvalid);
    }

    // The pinned archive is checked before parsing. Extract only missing or corrupt fixed entries.
    archive.rewind().map_err(|_| Error::ModelCache)?;
    let mut zip = zip::ZipArchive::new(BufReader::new(archive)).map_err(|_| Error::ModelInvalid)?;
    let mut staged = Vec::new();
    for &(name, hash) in files {
        let mut entry = zip.by_name(name).map_err(|_| Error::ModelInvalid)?;
        if entry.size() > release.bytes {
            return Err(Error::ModelInvalid);
        }
        let mut file = NamedTempFile::new_in(cache).map_err(|_| Error::ModelCache)?;
        let copied = io::copy(&mut entry.by_ref().take(release.bytes + 1), &mut file)
            .map_err(|_| Error::ModelCache)?;
        if copied != entry.size() {
            return Err(Error::ModelInvalid);
        }
        file.as_file().sync_all().map_err(|_| Error::ModelCache)?;
        file.rewind().map_err(|_| Error::ModelCache)?;
        let mut digest = Sha256::new();
        io::copy(file.as_file_mut(), &mut digest).map_err(|_| Error::ModelCache)?;
        if format!("{:x}", digest.finalize()) != hash {
            return Err(Error::ModelInvalid);
        }
        let path = cache.join(name);
        validate_local(&path, true).map_err(|_| Error::ModelCache)?;
        staged.push((path, file));
    }
    for (path, file) in staged {
        file.persist(path).map_err(|_| Error::ModelCache)?;
    }
    Ok(())
}

// Separate immutable version namespaces preserve a known-good older pack after
// a failed upgrade. M8.9 will migrate the existing GLiNER/OCR pins separately.
#[derive(Deserialize)]
struct ContextualPin<'a> {
    version: &'a str,
    #[serde(flatten, borrow)]
    release: Release<'a>,
}

fn contextual_pin() -> ContextualPin<'static> {
    serde_json::from_str(include_str!(
        "../../../../../tools/m8/contextual-model.json"
    ))
    .expect("embedded contextual model release manifest")
}

pub(super) fn contextual(
    automatic: bool,
    active: impl Fn() -> bool,
    progress: impl FnMut(u64, u64),
) -> Result<PathBuf, Error> {
    let pin = contextual_pin();
    let dir = directory(pin.version)?;
    let _lock = lock(&dir)?;
    provision_raw(
        &dir,
        &pin.release,
        || {
            if automatic && active() {
                download(&pin.release).map(|reader| CancelledRead {
                    reader,
                    active: &active,
                })
            } else {
                Err(Error::ModelMissing)
            }
        },
        progress,
    )
}

struct CancelledRead<R, F> {
    reader: R,
    active: F,
}

impl<R: Read, F: Fn() -> bool> Read for CancelledRead<R, F> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if !(self.active)() {
            return Err(io::Error::other("model provisioning was disabled"));
        }
        self.reader.read(buf)
    }
}

pub(super) fn import_contextual(path: &Path) -> Result<(), Error> {
    validate_local(path, false).map_err(|_| Error::ModelCache)?;
    let source = File::open(path).map_err(|_| Error::ModelCache)?;
    let pin = contextual_pin();
    if !source
        .metadata()
        .is_ok_and(|metadata| metadata.is_file() && metadata.len() == pin.release.bytes)
    {
        return Err(Error::ModelInvalid);
    }
    let dir = directory(pin.version)?;
    let _lock = lock(&dir)?;
    stage_raw(&dir, &pin.release, source, |_, _| {}).map(drop)
}

fn provision_raw<R: Read>(
    dir: &Path,
    release: &Release<'_>,
    fetch: impl FnOnce() -> Result<R, Error>,
    progress: impl FnMut(u64, u64),
) -> Result<PathBuf, Error> {
    let path = dir.join(release.file);
    if !needs_repair(&path, release.sha256, release.bytes)?
        && fs::metadata(&path).is_ok_and(|m| m.len() == release.bytes)
    {
        return Ok(path);
    }
    stage_raw(dir, release, fetch()?, progress)
}

fn stage_raw<R: Read>(
    dir: &Path,
    release: &Release<'_>,
    source: R,
    mut progress: impl FnMut(u64, u64),
) -> Result<PathBuf, Error> {
    let mut staged = NamedTempFile::new_in(dir).map_err(|_| Error::ModelCache)?;
    let mut source = source.take(release.bytes + 1);
    let mut digest = Sha256::new();
    let mut received = 0;
    let mut buffer = vec![0; 128 * 1024];
    progress(0, release.bytes);
    loop {
        let n = source.read(&mut buffer).map_err(|_| Error::ModelDownload)?;
        if n == 0 {
            break;
        }
        received += n as u64;
        if received > release.bytes {
            return Err(Error::ModelInvalid);
        }
        staged
            .write_all(&buffer[..n])
            .map_err(|_| Error::ModelCache)?;
        digest.update(&buffer[..n]);
        progress(received, release.bytes);
    }
    if received != release.bytes || format!("{:x}", digest.finalize()) != release.sha256 {
        return Err(Error::ModelInvalid);
    }
    staged.as_file().sync_all().map_err(|_| Error::ModelCache)?;
    let path = dir.join(release.file);
    validate_local(&path, true).map_err(|_| Error::ModelCache)?;
    // Even manual import cannot replace a matching, potentially in-use file.
    if needs_repair(&path, release.sha256, release.bytes)? {
        staged.persist(&path).map_err(|_| Error::ModelCache)?;
    }
    Ok(path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{cell::Cell, io::Cursor};
    use zip::write::SimpleFileOptions;

    #[test]
    fn exact_pin_resolves_the_dedicated_version_without_external_host() {
        let pin = contextual_pin();
        assert_eq!(pin.release.repository, "XavBertrand/pseudocraft");
        assert_eq!(pin.release.bytes, 1_117_320_736);
        assert_eq!(pin.release.tag.strip_prefix("model-"), Some(pin.version));
        assert_eq!(pin.release.sha256.len(), 64);
    }

    #[test]
    fn raw_cache_hits_never_fetch_and_repair_requires_exact_bytes() {
        let root = tempfile::tempdir().unwrap();
        let data = b"tiny pinned model";
        let digest = hash(data);
        let pin = Release {
            file: "test.gguf",
            ..release(data, &digest)
        };
        let observed = root.path().join(pin.file);
        assert_eq!(
            provision_raw::<Cursor<&[u8]>>(
                root.path(),
                &pin,
                || Err(Error::ModelMissing),
                |_, _| {}
            ),
            Err(Error::ModelMissing)
        );
        assert!(!observed.exists());
        let mut progress = Vec::new();
        assert_eq!(
            provision_raw(
                root.path(),
                &pin,
                || Ok(Cursor::new(data)),
                |current, total| {
                    assert!(!observed.exists());
                    progress.push((current, total));
                }
            )
            .unwrap(),
            observed
        );
        assert_eq!(progress.first(), Some(&(0, pin.bytes)));
        assert_eq!(progress.last(), Some(&(pin.bytes, pin.bytes)));
        provision_raw::<Cursor<&[u8]>>(
            root.path(),
            &pin,
            || panic!("verified cache must not fetch"),
            |_, _| {},
        )
        .unwrap();
        fs::write(&observed, b"wrong").unwrap();
        assert_eq!(
            provision_raw(root.path(), &pin, || Ok(Cursor::new(b"short")), |_, _| {}),
            Err(Error::ModelInvalid)
        );
        assert_eq!(fs::read(&observed).unwrap(), b"wrong");
        provision_raw(root.path(), &pin, || Ok(Cursor::new(data)), |_, _| {}).unwrap();
        assert_eq!(fs::read(&observed).unwrap(), data);
    }

    #[test]
    fn interrupted_raw_install_keeps_old_version_and_discards_temporary_file() {
        let root = tempfile::tempdir().unwrap();
        let older = root.path().join("v1");
        let later = root.path().join("v2");
        fs::create_dir(&older).unwrap();
        fs::create_dir(&later).unwrap();
        let bytes = b"old version";
        let expected = hash(bytes);
        let old_pin = Release {
            file: "test.gguf",
            ..release(bytes, &expected)
        };
        stage_raw(&older, &old_pin, Cursor::new(bytes), |_, _| {}).unwrap();
        let bytes = b"new version";
        let expected = hash(bytes);
        let new_pin = Release {
            file: "test.gguf",
            ..release(bytes, &expected)
        };
        let active = Cell::new(true);
        assert_eq!(
            stage_raw(
                &later,
                &new_pin,
                CancelledRead {
                    reader: Cursor::new(bytes),
                    active: || active.get()
                },
                |received, _| if received != 0 {
                    active.set(false);
                }
            ),
            Err(Error::ModelDownload)
        );
        assert_eq!(fs::read_dir(&later).unwrap().count(), 0);
        assert_eq!(fs::read(older.join(old_pin.file)).unwrap(), b"old version");
        stage_raw(&later, &new_pin, Cursor::new(bytes), |_, _| {}).unwrap();
        assert_eq!(fs::read(later.join(new_pin.file)).unwrap(), bytes);
    }

    #[test]
    fn installation_lock_is_exclusive_until_the_handle_closes() {
        let dir = tempfile::tempdir().unwrap();
        let guard = lock(dir.path()).unwrap();
        let second = File::options()
            .write(true)
            .open(dir.path().join(".install.lock"))
            .unwrap();
        assert!(second.try_lock().is_err());
        drop(guard);
        second.try_lock().unwrap();
    }

    fn archive() -> Vec<u8> {
        let mut writer = zip::ZipWriter::new(Cursor::new(Vec::new()));
        for name in ["model.onnx", "tokenizer.json", "ignored.json"] {
            let options =
                SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
            writer.start_file(name, options).unwrap();
            writer.write_all(name.as_bytes()).unwrap();
        }
        writer.finish().unwrap().into_inner()
    }

    fn release<'a>(bytes: &[u8], sha256: &'a str) -> Release<'a> {
        Release {
            repository: "",
            tag: "",
            file: "",
            bytes: bytes.len() as u64,
            sha256,
        }
    }

    fn hash(bytes: &[u8]) -> String {
        format!("{:x}", Sha256::digest(bytes))
    }

    #[test]
    #[ignore = "requires the validated GLiNER release ZIP"]
    fn installs_the_pinned_release_and_reuses_it_offline() {
        let archive = std::env::var_os("PSEUDOCRAFT_MODEL_ARCHIVE_TEST").unwrap();
        let root = tempfile::tempdir().unwrap();
        let release = pinned_release();
        let files = pinned_files();
        ensure_cached(
            root.path(),
            &files,
            &release,
            || Ok(File::open(&archive).unwrap()),
            |_, _| {},
        )
        .unwrap();
        assert_eq!(fs::read_dir(root.path()).unwrap().count(), files.len());
        ensure_cached::<File>(
            root.path(),
            &files,
            &release,
            || panic!("a verified cache must not fetch"),
            |_, _| {},
        )
        .unwrap();
        // An update can change the release metadata while pinning the same inference files.
        let updated_release = Release {
            tag: "updated-release",
            ..release
        };
        ensure_cached::<File>(
            root.path(),
            &files,
            &updated_release,
            || panic!("an update with the same model hashes must not fetch"),
            |_, _| {},
        )
        .unwrap();
    }

    #[test]
    fn fills_and_repairs_cache_and_skips_fetch_when_both_assets_match() {
        let root = tempfile::tempdir().unwrap();
        let cache = root.path();
        let bytes = archive();
        let expected = hash(&bytes);
        let release = release(&bytes, &expected);
        let hashes = MODEL_FILES.map(|name| hash(name.as_bytes()));
        let files = [
            (MODEL_FILES[0], hashes[0].as_str()),
            (MODEL_FILES[1], hashes[1].as_str()),
        ];
        let fetches = Cell::new(0);
        let fetch = || {
            fetches.set(fetches.get() + 1);
            Ok(Cursor::new(&bytes))
        };
        let mut progress = Vec::new();
        ensure_cached(cache, &files, &release, fetch, |received, total| {
            progress.push((received, total))
        })
        .unwrap();
        assert_eq!(progress.first(), Some(&(0, release.bytes)));
        assert_eq!(progress.last(), Some(&(release.bytes, release.bytes)));
        assert!(!cache.join("ignored.json").exists());

        ensure_cached(cache, &files, &release, fetch, |_, _| {
            panic!("a cache hit must not download")
        })
        .unwrap();
        assert_eq!(fetches.get(), 1);
        fs::write(cache.join("model.onnx"), b"corrupt").unwrap();
        ensure_cached(cache, &files, &release, fetch, |_, _| {}).unwrap();
        fs::remove_file(cache.join("tokenizer.json")).unwrap();
        ensure_cached(cache, &files, &release, fetch, |_, _| {}).unwrap();
        assert_eq!(fetches.get(), 3);
        for name in MODEL_FILES {
            assert_eq!(fs::read(cache.join(name)).unwrap(), name.as_bytes());
        }
    }

    #[test]
    fn local_import_rejects_an_invalid_archive_even_when_cache_is_ready() {
        let dir = tempfile::tempdir().unwrap();
        let bytes = archive();
        let expected = hash(&bytes);
        let release = release(&bytes, &expected);
        let model_hash = hash(b"model.onnx");
        let tokenizer_hash = hash(b"tokenizer.json");
        let files = [
            ("model.onnx", model_hash.as_str()),
            ("tokenizer.json", tokenizer_hash.as_str()),
        ];
        install_archive(
            dir.path(),
            &files,
            &release,
            || Ok(Cursor::new(&bytes)),
            |_, _| {},
        )
        .unwrap();
        let mut wrong = bytes.clone();
        wrong[0] ^= 1;
        assert_eq!(
            install_archive(
                dir.path(),
                &files,
                &release,
                || Ok(Cursor::new(wrong)),
                |_, _| {}
            ),
            Err(Error::ModelInvalid)
        );
        assert_eq!(
            fs::read(dir.path().join("model.onnx")).unwrap(),
            b"model.onnx"
        );
        assert_eq!(
            fs::read(dir.path().join("tokenizer.json")).unwrap(),
            b"tokenizer.json"
        );
    }

    #[test]
    fn failed_download_or_integrity_check_leaves_cache_retryable() {
        let root = tempfile::tempdir().unwrap();
        let cache = root.path();
        let bytes = archive();
        let expected = hash(&bytes);
        let release = release(&bytes, &expected);
        let model_hash = hash(b"model.onnx");
        let tokenizer_hash = hash(b"tokenizer.json");
        let files = [
            ("model.onnx", model_hash.as_str()),
            ("tokenizer.json", tokenizer_hash.as_str()),
        ];

        assert_eq!(
            ensure_cached::<Cursor<&[u8]>>(
                cache,
                &files,
                &release,
                || Err(Error::ModelDownload),
                |_, _| {}
            ),
            Err(Error::ModelDownload)
        );
        assert_eq!(
            ensure_cached(
                cache,
                &files,
                &release,
                || Ok(Cursor::new(&bytes[..bytes.len() - 1])),
                |_, _| {}
            ),
            Err(Error::ModelInvalid)
        );
        let mut tampered = bytes.clone();
        tampered[0] ^= 1;
        assert_eq!(
            ensure_cached(
                cache,
                &files,
                &release,
                || Ok(Cursor::new(tampered)),
                |_, _| {}
            ),
            Err(Error::ModelInvalid)
        );
        let wrong_files = [
            ("model.onnx", model_hash.as_str()),
            ("tokenizer.json", "wrong hash"),
        ];
        assert_eq!(
            ensure_cached(
                cache,
                &wrong_files,
                &release,
                || Ok(Cursor::new(&bytes)),
                |_, _| {}
            ),
            Err(Error::ModelInvalid)
        );
        assert_eq!(fs::read_dir(cache).unwrap().count(), 0);
        ensure_cached(
            cache,
            &files,
            &release,
            || Ok(Cursor::new(&bytes)),
            |_, _| {},
        )
        .unwrap();
    }
}

/// Only embedded manifests can authorize executable accelerator files.
#[derive(Deserialize)]
struct AcceleratorRegistry<'a> {
    schema: u8,
    #[serde(borrow)]
    packs: Vec<AcceleratorPin<'a>>,
}

#[derive(Deserialize)]
struct AcceleratorPin<'a> {
    version: &'a str,
    role: AcceleratorPack,
    #[serde(flatten, borrow)]
    release: Release<'a>,
    #[serde(borrow)]
    files: Vec<AcceleratorFile<'a>>,
}

#[derive(Clone, Copy, Deserialize, Eq, PartialEq)]
#[serde(rename_all = "snake_case")]
pub(super) enum AcceleratorPack {
    CudaOnnx,
    CudaQwen,
}

#[derive(Deserialize)]
struct AcceleratorFile<'a> {
    name: &'a str,
    bytes: u64,
    sha256: &'a str,
}

pub(super) struct VerifiedAccelerator {
    directory: PathBuf,
    names: Vec<&'static str>,
    // On Windows, deny write/delete sharing while any binary may be used.
    _files: Vec<File>,
}

impl VerifiedAccelerator {
    #[cfg(all(windows, target_arch = "x86_64"))]
    pub(super) fn dll_paths(&self) -> impl Iterator<Item = PathBuf> + '_ {
        self.names
            .iter()
            .filter(|name| name.ends_with(".dll"))
            .map(|name| self.directory.join(name))
    }

    pub(super) fn path(&self, name: &str) -> Option<PathBuf> {
        self.names
            .contains(&name)
            .then(|| self.directory.join(name))
    }
}

fn flat_filename(name: &str) -> bool {
    !name.is_empty()
        && !name.starts_with('.')
        && !name.ends_with('.')
        && name
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'.' | b'-' | b'_'))
        && !matches!(
            name.split('.')
                .next()
                .unwrap_or_default()
                .to_ascii_uppercase()
                .as_str(),
            "CON"
                | "NUL"
                | "PRN"
                | "AUX"
                | "COM1"
                | "COM2"
                | "COM3"
                | "COM4"
                | "COM5"
                | "COM6"
                | "COM7"
                | "COM8"
                | "COM9"
                | "LPT1"
                | "LPT2"
                | "LPT3"
                | "LPT4"
                | "LPT5"
                | "LPT6"
                | "LPT7"
                | "LPT8"
                | "LPT9"
        )
}

fn accelerator_registry() -> Result<AcceleratorRegistry<'static>, Error> {
    let registry: AcceleratorRegistry<'static> = serde_json::from_str(include_str!(
        "../../../../../tools/m8/accelerator-packs.json"
    ))
    .map_err(|_| Error::ModelInvalid)?;
    if registry.schema != 1
        || registry.packs.iter().enumerate().any(|(i, pin)| {
            pin.release.repository != "XavBertrand/pseudocraft"
                || !flat_filename(pin.version)
                || !flat_filename(pin.release.tag)
                || !flat_filename(pin.release.file)
                || registry.packs[..i]
                    .iter()
                    .any(|p| p.role == pin.role || p.version.eq_ignore_ascii_case(pin.version))
                || pin.files.is_empty()
                || pin.files.iter().enumerate().any(|(i, file)| {
                    !flat_filename(file.name)
                        || file.bytes == 0
                        || pin.files[..i]
                            .iter()
                            .any(|p| p.name.eq_ignore_ascii_case(file.name))
                })
        })
    {
        return Err(Error::ModelInvalid);
    }
    Ok(registry)
}

fn verified_accelerator(
    dir: &Path,
    pin: &AcceleratorPin<'static>,
) -> Result<VerifiedAccelerator, Error> {
    validate_local(dir, false).map_err(|_| Error::ModelCache)?;
    // Reject extra DLLs instead of trusting relative transitive dependency resolution.
    for entry in fs::read_dir(dir).map_err(|_| Error::ModelCache)? {
        let entry = entry.map_err(|_| Error::ModelCache)?;
        if !pin.files.iter().any(|p| entry.file_name() == p.name) {
            return Err(Error::ModelInvalid);
        }
    }
    let mut files = Vec::with_capacity(pin.files.len());
    for spec in &pin.files {
        let path = dir.join(spec.name);
        validate_local(&path, false).map_err(|_| Error::ModelInvalid)?;
        let mut options = File::options();
        options.read(true);
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt as _;
            options.share_mode(1); // FILE_SHARE_READ
        }
        let mut file = options.open(path).map_err(|_| Error::ModelInvalid)?;
        let meta = file.metadata().map_err(|_| Error::ModelInvalid)?;
        let mut hash = Sha256::new();
        if !meta.is_file()
            || meta.len() != spec.bytes
            || io::copy(&mut (&mut file).take(spec.bytes), &mut hash)
                .map_err(|_| Error::ModelInvalid)?
                != spec.bytes
            || format!("{:x}", hash.finalize()) != spec.sha256
        {
            return Err(Error::ModelInvalid);
        }
        files.push(file);
    }
    Ok(VerifiedAccelerator {
        directory: dir.to_owned(),
        names: pin.files.iter().map(|p| p.name).collect(),
        _files: files,
    })
}

pub(super) fn accelerator(
    role: AcceleratorPack,
    active: impl Fn() -> bool,
    progress: impl FnMut(u64, u64),
) -> Result<VerifiedAccelerator, Error> {
    let registry = accelerator_registry()?;
    let pin = registry
        .packs
        .iter()
        .find(|p| p.role == role)
        .ok_or(Error::ModelMissing)?;
    let cache = directory("accelerators")?;
    let _lock = lock(&cache)?;
    let slot = cache.join(pin.version);
    if let Ok(verified) = verified_accelerator(&slot, pin) {
        return Ok(verified);
    }
    if !active() {
        return Err(Error::ModelMissing);
    }
    let staged = tempfile::tempdir_in(&cache).map_err(|_| Error::ModelCache)?;
    let files: Vec<_> = pin
        .files
        .iter()
        .map(|file| (file.name, file.sha256))
        .collect();
    install_archive(
        staged.path(),
        &files,
        &pin.release,
        || {
            download(&pin.release).map(|reader| CancelledRead {
                reader,
                active: &active,
            })
        },
        progress,
    )?;
    // Verify the exact unlocked staging tree before publishing the directory.
    // Versions are immutable: never overwrite an old, possibly in-use directory.
    drop(verified_accelerator(staged.path(), pin)?);
    if !active() {
        return Err(Error::ModelMissing);
    }
    validate_local(&slot, true).map_err(|_| Error::ModelCache)?;
    if slot.exists() {
        return Err(Error::ModelInvalid);
    }
    fs::rename(staged.path(), &slot).map_err(|_| Error::ModelCache)?;
    verified_accelerator(&slot, pin)
}

#[cfg(test)]
mod accelerator_tests {
    use super::*;

    #[test]
    fn disabled_packs_require_neither_network_nor_cache() {
        assert!(matches!(
            accelerator(
                AcceleratorPack::CudaOnnx,
                || panic!("unexpected fetch"),
                |_, _| {}
            ),
            Err(Error::ModelMissing)
        ));
    }

    #[test]
    fn executable_pins_require_plain_names() {
        assert!(flat_filename("onnxruntime.dll"));
        for name in [
            "..", ".dll", "day.", "nul.dll", "COM1", "x:y", "b/x", "b\\x", "x y",
        ] {
            assert!(!flat_filename(name), "{name}");
        }
    }

    #[test]
    fn a_verified_pack_refuses_extra_or_modified_files() {
        const HASH: &str = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
        let dir = tempfile::tempdir().unwrap();
        let name = "test.dll";
        let path = dir.path().join(name);
        let pin = AcceleratorPin {
            version: "win-test-v1",
            role: AcceleratorPack::CudaOnnx,
            release: Release {
                repository: "",
                tag: "",
                file: "",
                bytes: 3,
                sha256: HASH,
            },
            files: vec![AcceleratorFile {
                name,
                bytes: 3,
                sha256: HASH,
            }],
        };
        fs::write(&path, b"abc").unwrap();
        let verified = verified_accelerator(dir.path(), &pin).unwrap();
        assert_eq!(verified.path(name), Some(path.clone()));
        assert_eq!(verified.path("extra.dll"), None);
        drop(verified);
        let extra = dir.path().join("extra.dll");
        fs::write(&extra, b"abc").unwrap();
        assert!(verified_accelerator(dir.path(), &pin).is_err());
        fs::remove_file(extra).unwrap();
        fs::write(&path, b"abd").unwrap();
        assert!(verified_accelerator(dir.path(), &pin).is_err());
    }
}
