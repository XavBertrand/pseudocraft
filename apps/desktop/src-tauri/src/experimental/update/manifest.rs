//! The signed description of a release, written by `scripts/sign-release.sh`.
//! Its exact bytes are verified before any of them is parsed.
use ring::signature::{ED25519, UnparsedPublicKey};
use serde::Deserialize;

const PRODUCT: &str = "PseudoCraft";
const SCHEMA: u64 = 1;
pub(super) const MANIFEST_LIMIT: usize = 4096;
pub(super) const SIGNATURE_BYTES: usize = 64;
/// Well above the portable ZIP, which weighs tens of megabytes.
pub(super) const ARCHIVE_LIMIT: u64 = 300 * 1024 * 1024;

pub(super) fn archive_name(version: Version) -> String {
    format!("{PRODUCT}-{version}-Windows-x64.zip")
}

pub(super) fn description_name(version: Version) -> String {
    format!("{PRODUCT}-{version}-update.json")
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Error {
    /// This build holds no usable public key.
    Unavailable,
    Signature,
    Manifest,
    /// Not the version of its release, or not newer than this one.
    Version,
}

/// `X.Y.Z`, without leading zeros, prefix or suffix. Ordered by number.
#[derive(Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub(super) struct Version([u64; 3]);

impl serde::Serialize for Version {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(self)
    }
}

impl Version {
    pub(super) fn parse(text: &str) -> Option<Self> {
        let mut parts = text.split('.');
        let mut numbers = [0; 3];
        for number in &mut numbers {
            let part = parts.next()?;
            if !part.bytes().all(|byte| byte.is_ascii_digit())
                || (part.len() > 1 && part.starts_with('0'))
            {
                return None;
            }
            *number = part.parse().ok()?;
        }
        parts.next().is_none().then_some(Self(numbers))
    }
}

impl std::fmt::Display for Version {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let [major, minor, patch] = self.0;
        write!(f, "{major}.{minor}.{patch}")
    }
}

#[derive(Clone, Copy)]
pub(super) struct PublicKey([u8; 32]);

impl PublicKey {
    /// The key built into this application. `absente` means there is none yet.
    #[cfg(not(feature = "update-trial"))]
    pub(super) fn embedded() -> Option<Self> {
        Self::parse(include_str!("../../../update-public-key.txt"))
    }

    /// The trial build, never published, trusts a throwaway key instead.
    #[cfg(feature = "update-trial")]
    pub(super) fn embedded() -> Option<Self> {
        Self::parse(env!("PSEUDOCRAFT_UPDATE_TRIAL_KEY"))
    }

    fn parse(text: &str) -> Option<Self> {
        let text = text.trim_end_matches(['\r', '\n']).as_bytes();
        if text.len() != 64 {
            return None;
        }
        let digit = |byte| match byte {
            b'0'..=b'9' => Some(byte - b'0'),
            b'a'..=b'f' => Some(byte - b'a' + 10),
            _ => None,
        };
        let mut key = [0; 32];
        for (byte, pair) in key.iter_mut().zip(text.chunks_exact(2)) {
            *byte = digit(pair[0])? << 4 | digit(pair[1])?;
        }
        Some(Self(key))
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Fields {
    schema: u64,
    product: String,
    version: String,
    file: String,
    size: u64,
    sha256: String,
}

#[derive(PartialEq, Eq, Debug)]
pub(super) struct Manifest {
    pub(super) version: Version,
    pub(super) file: String,
    pub(super) size: u64,
    /// 64 lowercase hexadecimal digits.
    pub(super) sha256: String,
}

/// Accepts the description of the release tagged `release`, for a build of
/// version `current`.
pub(super) fn verify(
    key: Option<&PublicKey>,
    json: &[u8],
    signature: &[u8],
    release: Version,
    current: Version,
) -> Result<Manifest, Error> {
    let key = key.ok_or(Error::Unavailable)?;
    if json.len() > MANIFEST_LIMIT {
        return Err(Error::Manifest);
    }
    if signature.len() != SIGNATURE_BYTES {
        return Err(Error::Signature);
    }
    UnparsedPublicKey::new(&ED25519, key.0)
        .verify(json, signature)
        .map_err(|_| Error::Signature)?;

    let fields: Fields = serde_json::from_slice(json).map_err(|_| Error::Manifest)?;
    let version = Version::parse(&fields.version).ok_or(Error::Manifest)?;
    let lowercase_hex = |byte: u8| matches!(byte, b'0'..=b'9' | b'a'..=b'f');
    if fields.schema != SCHEMA
        || fields.product != PRODUCT
        || fields.file != archive_name(version)
        || fields.size == 0
        || fields.size > ARCHIVE_LIMIT
        || fields.sha256.len() != 64
        || !fields.sha256.bytes().all(lowercase_hex)
    {
        return Err(Error::Manifest);
    }
    if version != release || version <= current {
        return Err(Error::Version);
    }
    Ok(Manifest {
        version,
        file: fields.file,
        size: fields.size,
        sha256: fields.sha256,
    })
}

#[cfg(test)]
#[path = "manifest_tests.rs"]
pub(super) mod tests;
