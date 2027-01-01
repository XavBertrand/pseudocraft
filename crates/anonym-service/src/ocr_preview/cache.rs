//! Provision pinned local OCR models. No input document reaches this module.
use crate::{
    files,
    model_store::{self, Install},
};
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::{self, Read, Write},
    path::Path,
};
use tempfile::NamedTempFile;

pub(super) type Asset = model_store::Asset<'static>;

pub(super) const DETECTOR: Asset = Asset {
    name: "text-detection.onnx",
    bytes: 2_499_479,
    sha256: "a917b23dbd9524b465df7e922641b3ff2981623df4ded5a0234004ef2fee7cfe",
    url: "https://github.com/XavBertrand/pseudocraft/releases/download/models-ocr-v1/text-detection.onnx",
};

pub(super) const LATIN: Asset = Asset {
    name: "latin_PP-OCRv5_rec_mobile.onnx",
    bytes: 7_904_513,
    sha256: "b20bd37c168a570f583afbc8cd7925603890efbcdc000a59e22c269d160b5f5a",
    url: "https://github.com/XavBertrand/pseudocraft/releases/download/models-ocr-v1/latin_PP-OCRv5_rec_mobile.onnx",
};

pub(super) const ORIENTATION: Asset = Asset {
    name: "PP-LCNet_x1_0_doc_ori.onnx",
    bytes: 6_788_069,
    sha256: "af9a0a4f317ff0709ce752067807f819cb15d883f8ecad89f28df1c6ee2d9c92",
    url: "https://github.com/XavBertrand/pseudocraft/releases/download/models-ocr-v1/PP-LCNet_x1_0_doc_ori.onnx",
};

/// Optional table-structure model. The distribution tag is pinned by M8.9.
pub const SLANET_NAME: &str = "slanet-plus.onnx";
pub const SLANET_BYTES: u64 = 7_782_138;
pub const SLANET_SHA256: &str = "7790c0c13ce064782c9d22ebeb16b4da8216f83d3ba576da962c106ef58386da";

const SLANET: Asset = Asset {
    name: SLANET_NAME,
    bytes: SLANET_BYTES,
    sha256: SLANET_SHA256,
    url: "https://github.com/XavBertrand/pseudocraft/releases/download/models-slanet-plus-v1/slanet-plus.onnx",
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    Local,
    Download,
    Integrity,
    Missing,
    /// Another installation is running.
    Busy,
    Cancelled,
    DiskFull,
}

impl From<model_store::Error> for Error {
    fn from(error: model_store::Error) -> Self {
        match error {
            model_store::Error::Missing => Self::Missing,
            model_store::Error::Busy => Self::Busy,
            model_store::Error::Cancelled => Self::Cancelled,
            model_store::Error::Network => Self::Download,
            model_store::Error::Integrity => Self::Integrity,
            model_store::Error::DiskFull => Self::DiskFull,
            // The OCR files have fixed addresses.
            model_store::Error::Unpublished | model_store::Error::Local => Self::Local,
        }
    }
}

#[derive(Clone, Copy)]
pub enum Pack {
    Base,
    Orientation,
    Slanet,
}

impl Pack {
    pub(crate) fn lock(self) -> &'static str {
        match self {
            Self::Base => ".download.lock",
            Self::Orientation => ".download-orientation.lock",
            Self::Slanet => ".download-slanet.lock",
        }
    }

    pub(crate) fn assets(self) -> &'static [Asset] {
        match self {
            Self::Base => &[DETECTOR, LATIN],
            Self::Orientation => &[ORIENTATION],
            Self::Slanet => &[SLANET],
        }
    }
}

/// The caller creates the per-user directory. Verify existing files first; only
/// missing assets without a verified local source can use the network.
pub fn prepare(dir: &Path, previous: Option<&Path>) -> Result<(), Error> {
    prepare_pack(dir, previous, Pack::Base, || true, |_, _| {})
}

pub fn prepare_orientation(dir: &Path) -> Result<(), Error> {
    prepare_pack(dir, None, Pack::Orientation, || true, |_, _| {})
}

pub fn prepare_pack(
    dir: &Path,
    previous: Option<&Path>,
    pack: Pack,
    allow_fetch: impl Fn() -> bool,
    progress: impl FnMut(u64, u64),
) -> Result<(), Error> {
    Install {
        dir,
        lock: pack.lock(),
        previous,
        origin: model_store::PUBLIC,
    }
    .run(pack.assets(), allow_fetch, progress)
    .map_err(Error::from)
}

/// Read-only cache checks. These never download, mutate, or need a model runtime.
pub fn base_ready(dir: &Path) -> Result<bool, Error> {
    Ok(valid(&dir.join(DETECTOR.name), DETECTOR)? && valid(&dir.join(LATIN.name), LATIN)?)
}

pub fn orientation_ready(dir: &Path) -> Result<bool, Error> {
    valid(&dir.join(ORIENTATION.name), ORIENTATION)
}

/// A missing optional model is not an error. An existing file with the
/// wrong size/hash is reported explicitly, not mistaken for an absent model.
pub fn slanet_ready(dir: &Path) -> Result<bool, Error> {
    let path = dir.join(SLANET.name);
    files::validate_local(dir, false).map_err(|_| Error::Local)?;
    match fs::symlink_metadata(&path) {
        Ok(meta) if meta.is_file() => {
            if valid(&path, SLANET)? {
                Ok(true)
            } else {
                Err(Error::Integrity)
            }
        }
        Ok(_) => Err(Error::Local),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(_) => Err(Error::Local),
    }
}

/// Import the pinned table-structure model from a local ONNX file. The
/// selected name is irrelevant; publish only verified bytes to the cache.
pub fn import_slanet(dir: &Path, source: &Path) -> Result<(), Error> {
    import_files(dir, &[(SLANET, source.to_path_buf())])
}

/// Install only the two exact pinned OCR files. Verify and stage both before
/// publishing either; each file is published atomically under the caller's lock.
pub fn import_base(dir: &Path, source: &Path) -> Result<(), Error> {
    if !source.is_dir() {
        return Err(Error::Local);
    }
    import_files(
        dir,
        &[
            (DETECTOR, source.join(DETECTOR.name)),
            (LATIN, source.join(LATIN.name)),
        ],
    )
}

/// Name is not trusted: the selected file must match the pinned ONNX bytes.
pub fn import_orientation(dir: &Path, source: &Path) -> Result<(), Error> {
    import_files(dir, &[(ORIENTATION, source.to_path_buf())])
}

fn import_files(dir: &Path, files: &[(Asset, std::path::PathBuf)]) -> Result<(), Error> {
    files::validate_local(dir, false).map_err(|_| Error::Local)?;
    let mut staged = Vec::new();
    for (spec, source) in files {
        if !valid(source, *spec)? {
            return Err(Error::Integrity);
        }
        let reader = files::open_read(source).map_err(|_| Error::Local)?;
        let path = dir.join(spec.name);
        // Reject links/reparse points before publishing anything.
        files::validate_local(&path, true).map_err(|_| Error::Local)?;
        staged.push((path, *spec, stage_bytes(dir, *spec, reader, |_| {})?));
    }
    for (path, spec, temporary) in staged {
        publish(&path, spec, temporary)?;
    }
    Ok(())
}

fn valid(path: &Path, spec: Asset) -> Result<bool, Error> {
    model_store::valid(path, spec).map_err(Error::from)
}

fn stage_bytes(
    dir: &Path,
    spec: Asset,
    reader: impl Read,
    mut progress: impl FnMut(u64),
) -> Result<NamedTempFile, Error> {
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
        progress(count);
    }
    if count != spec.bytes || format!("{:x}", hash.finalize()) != spec.sha256 {
        return Err(Error::Integrity);
    }
    temporary.as_file().sync_all().map_err(|_| Error::Local)?;
    Ok(temporary)
}

fn publish(path: &Path, spec: Asset, temporary: NamedTempFile) -> Result<(), Error> {
    files::validate_local(path, true).map_err(|_| Error::Local)?;
    if temporary.persist(path).is_err() && !valid(path, spec)? {
        return Err(Error::Local);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const FIXTURE: Asset = Asset {
        name: "test.onnx",
        bytes: 3,
        sha256: "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad",
        url: "",
    };

    #[test]
    fn release_registry_uses_existing_ocr_pins_and_exact_slanet_pin() {
        let release: serde_json::Value =
            serde_json::from_str(include_str!("../../../../tools/m3b/ocr-model-release.json"))
                .unwrap();
        let assets = release["assets"].as_array().unwrap();
        for pin in [DETECTOR, LATIN, ORIENTATION] {
            let item = assets
                .iter()
                .find(|asset| asset["file"] == pin.name)
                .unwrap();
            assert_eq!(item["bytes"], pin.bytes);
            assert_eq!(item["sha256"], pin.sha256);
        }
        let registry: serde_json::Value =
            serde_json::from_str(include_str!("../../../../tools/m8/model-registry.json")).unwrap();
        let table = registry["packs"]
            .as_array()
            .unwrap()
            .iter()
            .find(|pin| pin["kind"] == "slanet")
            .unwrap();
        assert_eq!(table["bytes"], SLANET.bytes);
        assert_eq!(table["sha256"], SLANET.sha256);
        assert_eq!(table["required_files"][0], SLANET.name);
        let tag = table["tag"].as_str().unwrap();
        assert_eq!(
            SLANET.url,
            format!(
                "https://github.com/XavBertrand/pseudocraft/releases/download/{tag}/{}",
                SLANET.name
            )
        );
    }

    #[test]
    fn local_pack_verifies_all_assets_before_publication() {
        let src = tempfile::tempdir().unwrap();
        let dst = tempfile::tempdir().unwrap();
        let second = Asset {
            name: "second.onnx",
            ..FIXTURE
        };
        let first_source = src.path().join("first");
        let second_source = src.path().join("second");
        fs::write(&first_source, b"abc").unwrap();
        fs::write(&second_source, b"bad").unwrap();
        let incoming = [(FIXTURE, first_source), (second, second_source.clone())];
        assert_eq!(import_files(dst.path(), &incoming), Err(Error::Integrity));
        assert_eq!(fs::read_dir(dst.path()).unwrap().count(), 0);
        fs::write(second_source, b"abc").unwrap();
        import_files(dst.path(), &incoming).unwrap();
        assert!(valid(&dst.path().join(FIXTURE.name), FIXTURE).unwrap());
        assert!(valid(&dst.path().join(second.name), second).unwrap());
    }

    #[test]
    #[ignore = "requires a directory containing the three exact pinned public OCR weights"]
    fn imports_the_pinned_models_without_network() {
        let source =
            std::path::PathBuf::from(std::env::var_os("PSEUDOCRAFT_OFFLINE_OCR_TEST_DIR").unwrap());
        let cache = tempfile::tempdir().unwrap();
        assert!(!base_ready(cache.path()).unwrap());
        import_base(cache.path(), &source).unwrap();
        assert!(base_ready(cache.path()).unwrap());
        assert!(!orientation_ready(cache.path()).unwrap());
        import_orientation(cache.path(), &source.join(ORIENTATION.name)).unwrap();
        assert!(orientation_ready(cache.path()).unwrap());
    }

    #[test]
    fn optional_slanet_distinguishes_missing_and_invalid_without_touching_base_ocr() {
        let cache = tempfile::tempdir().unwrap();
        let corrupt = cache.path().join(SLANET_NAME);
        assert_eq!(slanet_ready(cache.path()), Ok(false));
        fs::write(&corrupt, b"wrong bytes").unwrap();
        assert_eq!(slanet_ready(cache.path()), Err(Error::Integrity));
        assert_eq!(base_ready(cache.path()), Ok(false));

        // Use the correct size so the import must verify the SHA-256.
        let source = tempfile::NamedTempFile::new().unwrap();
        source.as_file().set_len(SLANET_BYTES).unwrap();
        // Windows opens verified inputs with FILE_SHARE_READ only.
        // Close the fixture's write handle but keep its path until cleanup.
        let source = source.into_temp_path();
        assert_eq!(import_slanet(cache.path(), &source), Err(Error::Integrity));
        assert_eq!(fs::read(corrupt).unwrap(), b"wrong bytes");
        assert_eq!(fs::read_dir(cache.path()).unwrap().count(), 1);
    }

    #[test]
    #[ignore = "requires a local copy of the exact pinned public SLANet+ weights"]
    fn imports_slanet_offline_and_accepts_prior_manual_install() {
        let source = std::path::PathBuf::from(
            std::env::var_os("PSEUDOCRAFT_OFFLINE_SLANET_TEST_FILE").unwrap(),
        );
        let cache = tempfile::tempdir().unwrap();
        import_slanet(cache.path(), &source).unwrap();
        assert_eq!(slanet_ready(cache.path()), Ok(true));
        assert_eq!(base_ready(cache.path()), Ok(false));

        let old_cache = tempfile::tempdir().unwrap();
        fs::copy(source, old_cache.path().join(SLANET_NAME)).unwrap();
        assert_eq!(slanet_ready(old_cache.path()), Ok(true));
    }

    #[test]
    #[ignore = "fetches the three pinned GitHub assets over HTTPS"]
    fn fetches_the_pinned_models_by_https() {
        let cache = tempfile::tempdir().unwrap();
        prepare(cache.path(), None).unwrap();
        assert!(base_ready(cache.path()).unwrap());
        assert!(!orientation_ready(cache.path()).unwrap());
        prepare_orientation(cache.path()).unwrap();
        assert!(orientation_ready(cache.path()).unwrap());
        for spec in [DETECTOR, LATIN, ORIENTATION] {
            assert!(valid(&cache.path().join(spec.name), spec).unwrap());
            prepare_pack(cache.path(), None, Pack::Base, || false, |_, _| {}).unwrap();
        }
    }
}
