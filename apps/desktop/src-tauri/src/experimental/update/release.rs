//! The newest official release which is newer than this build, and whose signed
//! description holds. Everything before the signature is untrusted.
use super::{
    Error, Installation,
    manifest::{self, MANIFEST_LIMIT, Manifest, PublicKey, SIGNATURE_BYTES, Version},
    transfer::Origin,
};
use serde::Deserialize;
use serde_json::Value;

const LIST_LIMIT: usize = 2 * 1024 * 1024;

#[derive(Deserialize)]
struct Release {
    tag_name: String,
    draft: bool,
    prerelease: bool,
    assets: Vec<Value>,
}

/// `None` also when the newest candidate is not validly signed: an older one is
/// never offered in its place. Writes nothing.
pub(super) fn search(
    _: &Installation,
    origin: &Origin,
    key: Option<&PublicKey>,
    current: Version,
) -> Result<Option<Manifest>, Error> {
    let key = key.ok_or(Error::Unavailable)?;
    let list = origin.small(&origin.releases(), LIST_LIMIT)?;
    let list: Vec<Value> = serde_json::from_slice(&list).map_err(|_| Error::Response)?;
    let Some(version) = list
        .into_iter()
        .filter_map(candidate)
        .filter(|version| *version > current)
        .max()
    else {
        return Ok(None);
    };
    let name = manifest::description_name(version);
    let fetch = |name: &str, limit| origin.small(&origin.asset(version, name), limit);
    let documents = fetch(&name, MANIFEST_LIMIT)
        .and_then(|json| Ok((json, fetch(&format!("{name}.sig"), SIGNATURE_BYTES)?)));
    let (json, signature) = match documents {
        Ok(documents) => documents,
        Err(Error::Response) => return Ok(None),
        Err(error) => return Err(error),
    };
    Ok(manifest::verify(Some(key), &json, &signature, version, current).ok())
}

/// A published, final release holding its three files.
fn candidate(entry: Value) -> Option<Version> {
    let release: Release = serde_json::from_value(entry).ok()?;
    if release.draft || release.prerelease {
        return None;
    }
    let version = Version::parse(release.tag_name.strip_prefix('v')?)?;
    let description = manifest::description_name(version);
    let signature = format!("{description}.sig");
    let has = |name: &str| {
        release
            .assets
            .iter()
            .any(|asset| asset.get("name").and_then(Value::as_str) == Some(name))
    };
    (has(&manifest::archive_name(version)) && has(&description) && has(&signature))
        .then_some(version)
}
