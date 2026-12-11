//! Separate opt-in experimental artifact. Does not use P1 or modify case storage.
use super::{Protector, StoreError, windows::Dpapi};
use crate::files;
use std::{
    io::{Read, Write},
    path::Path,
};
use zeroize::Zeroizing;

const MAGIC: &[u8] = b"PseudoCraft\0experimental-gliner2-capture\0v1\0";
const MAX_CAPTURE: usize = 60 * 1024 * 1024;
const MAX_ENCRYPTED: usize = MAX_CAPTURE + 64 * 1024;

/// Protect in memory before any write. There is deliberately no non-Windows
/// production fallback and no plaintext temporary file.
fn seal_experimental_capture(payload: &[u8]) -> Result<Vec<u8>, StoreError> {
    if payload.is_empty() || payload.len() > MAX_CAPTURE {
        return Err(StoreError::UnsupportedPayload);
    }
    let mut plain = Zeroizing::new(Vec::new());
    plain
        .try_reserve_exact(MAGIC.len() + payload.len())
        .map_err(|_| StoreError::UnsupportedPayload)?;
    plain.extend_from_slice(MAGIC);
    plain.extend_from_slice(payload);
    let sealed = Dpapi.protect(&plain)?;
    if sealed.len() > MAX_ENCRYPTED {
        return Err(StoreError::UnsupportedPayload);
    }
    Ok(sealed)
}

pub struct ProtectedCapture(Zeroizing<Vec<u8>>);

impl ProtectedCapture {
    pub const MAX_ENCRYPTED_BYTES: usize = MAX_ENCRYPTED;

    /// Authenticate and check the artifact domain before exposing its body.
    /// The caller must still validate the capture format and source binding.
    pub fn open(sealed: &[u8]) -> Result<Self, StoreError> {
        if sealed.is_empty() || sealed.len() > MAX_ENCRYPTED {
            return Err(StoreError::UnsupportedPayload);
        }
        let plain = Dpapi.unprotect(sealed)?;
        let payload = plain.strip_prefix(MAGIC).ok_or(StoreError::Integrity)?;
        if payload.is_empty() || payload.len() > MAX_CAPTURE {
            return Err(StoreError::UnsupportedPayload);
        }
        Ok(Self(plain))
    }

    pub fn payload(&self) -> &[u8] {
        &self.0[MAGIC.len()..]
    }
}

/// Preflight a new local artifact, encrypt before creating the temporary file,
/// and use non-clobbering atomic publication.
pub fn write_experimental_capture(path: &Path, payload: &[u8]) -> Result<(), StoreError> {
    files::validate_local(path, true).map_err(|_| StoreError::LocalEnvironment)?;
    if path.extension().and_then(|ext| ext.to_str()) != Some("pcncap") {
        return Err(StoreError::LocalEnvironment);
    }
    let directory = path.parent().ok_or(StoreError::LocalEnvironment)?;
    let sealed = seal_experimental_capture(payload)?;
    let mut temporary = tempfile::Builder::new()
        .prefix(".nemo-capture-")
        .tempfile_in(directory)
        .map_err(|_| StoreError::Storage)?;
    temporary
        .write_all(&sealed)
        .map_err(|_| StoreError::Storage)?;
    temporary
        .as_file()
        .sync_all()
        .map_err(|_| StoreError::Storage)?;
    files::validate_local(path, true).map_err(|_| StoreError::LocalEnvironment)?;
    temporary
        .persist_noclobber(path)
        .map_err(|_| StoreError::Storage)?;
    Ok(())
}

pub fn read_experimental_capture(path: &Path) -> Result<ProtectedCapture, StoreError> {
    files::validate_local(path, false).map_err(|_| StoreError::LocalEnvironment)?;
    let file = files::open_read(path).map_err(|_| StoreError::Storage)?;
    let metadata = file.metadata().map_err(|_| StoreError::Storage)?;
    if !metadata.is_file() || metadata.len() > MAX_ENCRYPTED as u64 {
        return Err(StoreError::UnsupportedPayload);
    }
    let mut sealed = Vec::new();
    file.take(MAX_ENCRYPTED as u64 + 1)
        .read_to_end(&mut sealed)
        .map_err(|_| StoreError::Storage)?;
    ProtectedCapture::open(&sealed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn experimental_capture_dpapi_rejects_tampering_and_unrelated_envelopes() {
        let marker = b"NeMo synthetic experiment witness";
        let mut sealed = seal_experimental_capture(marker).unwrap();
        assert_eq!(ProtectedCapture::open(&sealed).unwrap().payload(), marker);
        assert!(ProtectedCapture::open(marker).is_err());
        assert!(ProtectedCapture::open(&Dpapi.protect(marker).unwrap()).is_err());
        let index = sealed.len() / 2;
        sealed[index] ^= 0x80;
        assert!(ProtectedCapture::open(&sealed).is_err());
    }
}
