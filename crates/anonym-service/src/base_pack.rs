//! The Base detection pack: the files `base_pack.json` pins, at one commit of
//! one repository, or copied from a folder with the same checks. A manifest
//! which names no commit can only be imported.
use crate::model_store::{self, Asset, Error, Install, Origin};
use serde::Deserialize;
use std::{path::Path, sync::LazyLock};

#[derive(Deserialize)]
struct Pin {
    schema: u8,
    repository: Option<String>,
    revision: Option<String>,
    files: Vec<File>,
}

#[derive(Deserialize)]
struct File {
    name: String,
    bytes: u64,
    sha256: String,
}

static PIN: LazyLock<Pin> = LazyLock::new(|| {
    let pin: Pin =
        serde_json::from_str(include_str!("base_pack.json")).expect("embedded Base pack manifest");
    assert_eq!(pin.schema, 1, "unsupported Base pack manifest");
    pin
});

const LOCK: &str = ".download.lock";
const HUB: &str = "https://huggingface.co";

/// The repository and commit which are pinned, if any.
pub fn identity() -> (Option<&'static str>, Option<&'static str>) {
    (PIN.repository.as_deref(), PIN.revision.as_deref())
}

/// The address of each file, only for a whole commit of a named repository: a
/// branch or a tag could change under the same address.
fn addresses(pin: &Pin, server: &str) -> Option<Vec<String>> {
    let repository = pin.repository.as_deref().filter(|name| {
        let mut parts = name.split('/');
        let safe = |part: Option<&str>| {
            part.is_some_and(|part| {
                !part.is_empty()
                    && !part.starts_with('.')
                    && part
                        .chars()
                        .all(|c| c.is_ascii_alphanumeric() || "-_.".contains(c))
            })
        };
        safe(parts.next()) && safe(parts.next()) && parts.next().is_none()
    })?;
    let revision = pin.revision.as_deref().filter(|revision| {
        revision.len() == 40
            && revision
                .bytes()
                .all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
    })?;
    Some(
        pin.files
            .iter()
            .map(|file| format!("{server}/{repository}/resolve/{revision}/{}", file.name))
            .collect(),
    )
}

/// The size of the whole pack.
pub fn bytes() -> u64 {
    PIN.files.iter().map(|file| file.bytes).sum()
}

/// The bytes of the pack already in `dir`, sizes only.
pub fn received(dir: &Path) -> u64 {
    let urls = addresses(&PIN, HUB);
    model_store::received(dir, &assets(&PIN, urls.as_deref()))
}

/// Whether a download of this pack was left half way in `dir`.
pub fn interrupted(dir: &Path) -> bool {
    let urls = addresses(&PIN, HUB);
    model_store::interrupted(dir, &assets(&PIN, urls.as_deref()))
}

/// Makes the pack of `dir` complete and verified. Nothing is fetched unless
/// `allowed`, which also cancels a running transfer.
pub fn prepare(
    dir: &Path,
    allowed: impl Fn() -> bool,
    progress: impl FnMut(u64, u64),
) -> Result<(), Error> {
    let at = (&*PIN, HUB, model_store::PUBLIC);
    install(at, dir, None, allowed, progress)
}

/// Copies the pack from a folder, each file checked as a downloaded one.
pub fn import(dir: &Path, source: &Path, progress: impl FnMut(u64, u64)) -> Result<(), Error> {
    let at = (&*PIN, HUB, model_store::PUBLIC);
    install(at, dir, Some(source), || false, progress).map_err(|error| match error {
        // A folder without every file is not this pack.
        Error::Missing => Error::Integrity,
        other => other,
    })
}

fn install(
    (pin, server, origin): (&Pin, &str, Origin),
    dir: &Path,
    previous: Option<&Path>,
    allowed: impl Fn() -> bool,
    progress: impl FnMut(u64, u64),
) -> Result<(), Error> {
    let urls = addresses(pin, server);
    let assets = assets(pin, urls.as_deref());
    let install = Install {
        dir,
        lock: LOCK,
        previous,
        origin,
    };
    if urls.is_some() {
        return install.run(&assets, allowed, progress);
    }
    // Nothing to fetch: what is here or in the folder is all there is.
    match install.run(&assets, || false, progress) {
        Err(Error::Missing) if allowed() => Err(Error::Unpublished),
        other => other,
    }
}

fn assets<'a>(pin: &'a Pin, urls: Option<&'a [String]>) -> Vec<Asset<'a>> {
    pin.files
        .iter()
        .enumerate()
        .map(|(at, file)| Asset {
            name: &file.name,
            bytes: file.bytes,
            sha256: &file.sha256,
            url: urls.map_or("", |urls| &urls[at]),
        })
        .collect()
}

#[cfg(test)]
#[path = "base_pack_tests.rs"]
mod tests;
