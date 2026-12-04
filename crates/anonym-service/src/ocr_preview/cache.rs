//! Provision pinned local OCR models. No input document reaches this module.
use crate::files;
use sha2::{Digest, Sha256};
use std::{
    cell::OnceCell,
    fs,
    io::{self, Read, Write},
    path::Path,
    sync::Arc,
    time::Duration,
};
use tempfile::NamedTempFile;

#[derive(Clone, Copy)]
pub(super) struct Asset {
    pub name: &'static str,
    pub bytes: u64,
    pub sha256: &'static str,
    url: &'static str,
}

pub(super) const DETECTOR: Asset = Asset {
    name: "text-detection.onnx",
    bytes: 2_499_479,
    sha256: "a917b23dbd9524b465df7e922641b3ff2981623df4ded5a0234004ef2fee7cfe",
    url: "https://ocrs-models.s3-accelerate.amazonaws.com/text-detection.onnx",
};

pub(super) const LATIN: Asset = Asset {
    name: "latin_PP-OCRv5_rec_mobile.onnx",
    bytes: 7_904_513,
    sha256: "b20bd37c168a570f583afbc8cd7925603890efbcdc000a59e22c269d160b5f5a",
    url: "https://www.modelscope.cn/models/RapidAI/RapidOCR/resolve/v3.10.0/onnx/PP-OCRv5/rec/latin_PP-OCRv5_rec_mobile.onnx",
};

pub(super) const ORIENTATION: Asset = Asset {
    name: "PP-LCNet_x1_0_doc_ori.onnx",
    bytes: 6_788_069,
    sha256: "af9a0a4f317ff0709ce752067807f819cb15d883f8ecad89f28df1c6ee2d9c92",
    url: "https://huggingface.co/PaddlePaddle/PP-LCNet_x1_0_doc_ori_onnx/resolve/7330ab7039123e46af2dc03154b9969aa412c61d/inference.onnx",
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    Local,
    Download,
    Integrity,
}

/// The caller creates the per-user directory. Copy prior manual assets only
/// if valid, otherwise obtain the pinned bytes with a bounded HTTPS download.
pub fn prepare(dir: &Path, previous: Option<&Path>) -> Result<(), Error> {
    files::validate_local(dir, false).map_err(|_| Error::Local)?;
    let previous = previous.filter(|path| files::validate_local(path, false).is_ok());
    let agent = OnceCell::new();
    for spec in [DETECTOR, LATIN] {
        install(dir, previous, spec, || {
            agent
                .get_or_init(https_agent)
                .get(spec.url)
                .set("Accept-Encoding", "identity")
                .call()
                .map(ureq::Response::into_reader)
                .map_err(|_| Error::Download)
        })?;
    }
    Ok(())
}

/// Optional: an offline installation with the two verified recognition models
/// remains usable even if orientation cannot be provisioned.
pub fn prepare_orientation(dir: &Path) -> Result<(), Error> {
    files::validate_local(dir, false).map_err(|_| Error::Local)?;
    install(dir, None, ORIENTATION, || {
        https_agent()
            .get(ORIENTATION.url)
            .set("Accept-Encoding", "identity")
            .call()
            .map(ureq::Response::into_reader)
            .map_err(|_| Error::Download)
    })
}

fn https_agent() -> ureq::Agent {
    // Keep public roots and honor the host trust store (e.g. a managed
    // workstation's proxy). Do not change the separate GLiNER HTTP client.
    let mut roots = rustls::RootCertStore::empty();
    roots.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
    roots.add_parsable_certificates(rustls_native_certs::load_native_certs().certs);
    let tls = rustls::ClientConfig::builder()
        .with_root_certificates(roots)
        .with_no_client_auth();
    ureq::AgentBuilder::new()
        .https_only(true)
        .try_proxy_from_env(true)
        .tls_config(Arc::new(tls))
        .redirects(5)
        .timeout_connect(Duration::from_secs(15))
        .timeout_read(Duration::from_secs(20))
        .timeout(Duration::from_secs(60))
        .build()
}

fn valid(path: &Path, spec: Asset) -> Result<bool, Error> {
    match fs::symlink_metadata(path) {
        Ok(meta) if meta.is_file() => {
            files::validate_local(path, false).map_err(|_| Error::Local)?;
            let file = files::open_read(path).map_err(|_| Error::Local)?;
            if file.metadata().map_err(|_| Error::Local)?.len() != spec.bytes {
                return Ok(false);
            }
            let mut hash = Sha256::new();
            let n =
                io::copy(&mut file.take(spec.bytes + 1), &mut hash).map_err(|_| Error::Local)?;
            Ok(n == spec.bytes && format!("{:x}", hash.finalize()) == spec.sha256)
        }
        Ok(_) => Err(Error::Local),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(_) => Err(Error::Local),
    }
}

fn install<R: Read>(
    dir: &Path,
    previous: Option<&Path>,
    spec: Asset,
    fetch: impl FnOnce() -> Result<R, Error>,
) -> Result<(), Error> {
    let path = dir.join(spec.name);
    if valid(&path, spec)? {
        return Ok(());
    }
    if let Some(old) = previous.map(|d| d.join(spec.name))
        && valid(&old, spec).unwrap_or(false)
        && let Ok(reader) = files::open_read(&old)
        && stage(dir, &path, spec, reader).is_ok()
    {
        return Ok(());
    }
    stage(dir, &path, spec, fetch()?)
}

fn stage(dir: &Path, path: &Path, spec: Asset, reader: impl Read) -> Result<(), Error> {
    let mut temporary = NamedTempFile::new_in(dir).map_err(|_| Error::Local)?;
    let mut input = reader.take(spec.bytes + 1);
    let mut hash = Sha256::new();
    let mut buffer = [0; 32 * 1024];
    let mut count = 0;
    loop {
        let n = input.read(&mut buffer).map_err(|_| Error::Download)?;
        if n == 0 {
            break;
        }
        count += n as u64;
        if count > spec.bytes {
            return Err(Error::Integrity);
        }
        temporary
            .write_all(&buffer[..n])
            .map_err(|_| Error::Local)?;
        hash.update(&buffer[..n]);
    }
    if count != spec.bytes || format!("{:x}", hash.finalize()) != spec.sha256 {
        return Err(Error::Integrity);
    }
    temporary.as_file().sync_all().map_err(|_| Error::Local)?;
    files::validate_local(path, true).map_err(|_| Error::Local)?;
    if temporary.persist(path).is_err() && !valid(path, spec)? {
        return Err(Error::Local);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{cell::Cell, io::Cursor};

    const FIXTURE: Asset = Asset {
        name: "test.onnx",
        bytes: 3,
        sha256: "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad",
        url: "",
    };

    #[test]
    fn caches_and_repairs_only_when_needed() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(FIXTURE.name);
        let fetches = Cell::new(0);
        let fetch = || {
            fetches.set(fetches.get() + 1);
            Ok(Cursor::new(b"abc"))
        };
        install(dir.path(), None, FIXTURE, fetch).unwrap();
        assert_eq!(fs::read(&path).unwrap(), b"abc");
        install(dir.path(), None, FIXTURE, fetch).unwrap();
        assert_eq!(fetches.get(), 1);
        fs::write(&path, b"xyz").unwrap();
        install(dir.path(), None, FIXTURE, fetch).unwrap();
        assert_eq!(fetches.get(), 2);
        assert!(valid(&path, FIXTURE).unwrap());
    }

    #[test]
    fn rejects_truncated_oversize_or_tampered_bytes_without_publishing() {
        let dir = tempfile::tempdir().unwrap();
        for data in [b"ab".as_slice(), b"abcd", b"xyz"] {
            assert_eq!(
                install(dir.path(), None, FIXTURE, || Ok(Cursor::new(data))),
                Err(Error::Integrity)
            );
            assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 0);
        }
        assert_eq!(
            install::<Cursor<&[u8]>>(dir.path(), None, FIXTURE, || Err(Error::Download)),
            Err(Error::Download)
        );
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 0);
        install(dir.path(), None, FIXTURE, || Ok(Cursor::new(b"abc"))).unwrap();
    }

    #[test]
    fn migrates_a_verified_legacy_asset_even_offline() {
        let old = tempfile::tempdir().unwrap();
        let new = tempfile::tempdir().unwrap();
        fs::write(old.path().join(FIXTURE.name), b"abc").unwrap();
        install::<Cursor<&[u8]>>(new.path(), Some(old.path()), FIXTURE, || {
            panic!("valid legacy assets do not need a download")
        })
        .unwrap();
        assert!(valid(&old.path().join(FIXTURE.name), FIXTURE).unwrap());
        assert!(valid(&new.path().join(FIXTURE.name), FIXTURE).unwrap());
    }

    #[cfg(unix)]
    #[test]
    fn refuses_symlink_destinations_without_fetching() {
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("unrelated");
        fs::write(&target, b"keep").unwrap();
        std::os::unix::fs::symlink(&target, dir.path().join(FIXTURE.name)).unwrap();
        assert_eq!(
            install::<Cursor<&[u8]>>(dir.path(), None, FIXTURE, || {
                panic!("do not follow a symlink")
            }),
            Err(Error::Local)
        );
        assert_eq!(fs::read(&target).unwrap(), b"keep");
    }

    #[test]
    #[ignore = "fetches the two real models over HTTPS"]
    fn fetches_the_pinned_models_by_https() {
        let cache = tempfile::tempdir().unwrap();
        prepare(cache.path(), None).unwrap();
        for spec in [DETECTOR, LATIN] {
            assert!(valid(&cache.path().join(spec.name), spec).unwrap());
            install::<Cursor<&[u8]>>(cache.path(), None, spec, || {
                panic!("verified models must be reusable offline")
            })
            .unwrap();
        }
    }
}
