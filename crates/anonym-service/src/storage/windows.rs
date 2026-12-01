use super::{Protector, StoreError};
use std::{
    fs, io,
    os::windows::fs::MetadataExt,
    path::Path,
    ptr::{null, null_mut},
    slice,
};
use windows_sys::Win32::{
    Foundation::LocalFree,
    Security::Cryptography::{
        CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CryptProtectData, CryptUnprotectData,
    },
};
use zeroize::{Zeroize, Zeroizing};

pub(super) struct Dpapi;

impl Protector for Dpapi {
    fn protect(&self, bytes: &[u8]) -> Result<Vec<u8>, StoreError> {
        let input = blob(bytes).ok_or(StoreError::ProtectionFailed)?;
        let mut output = Output::default();
        // The default DPAPI scope is the current user. Forbid credential prompts.
        let success = unsafe {
            CryptProtectData(
                &input,
                null(),
                null(),
                null(),
                null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut output.0,
            )
        };
        output.copy(success).ok_or(StoreError::ProtectionFailed)
    }

    fn unprotect(&self, bytes: &[u8]) -> Result<Zeroizing<Vec<u8>>, StoreError> {
        let input = blob(bytes).ok_or(StoreError::DecryptionFailed)?;
        let mut output = Output::default();
        let success = unsafe {
            CryptUnprotectData(
                &input,
                null_mut(),
                null(),
                null(),
                null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut output.0,
            )
        };
        output
            .copy(success)
            .map(Zeroizing::new)
            .ok_or(StoreError::DecryptionFailed)
    }
}

fn blob(bytes: &[u8]) -> Option<CRYPT_INTEGER_BLOB> {
    Some(CRYPT_INTEGER_BLOB {
        cbData: bytes.len().try_into().ok()?,
        pbData: bytes.as_ptr().cast_mut(),
    })
}

#[derive(Default)]
struct Output(CRYPT_INTEGER_BLOB);

impl Output {
    fn copy(&self, success: i32) -> Option<Vec<u8>> {
        if success == 0 || self.0.pbData.is_null() || self.0.cbData == 0 {
            return None;
        }
        // On success the API owns a LocalAlloc buffer until we release it.
        Some(unsafe { slice::from_raw_parts(self.0.pbData, self.0.cbData as usize) }.to_vec())
    }
}

impl Drop for Output {
    fn drop(&mut self) {
        if !self.0.pbData.is_null() {
            unsafe {
                slice::from_raw_parts_mut(self.0.pbData, self.0.cbData as usize).zeroize();
                LocalFree(self.0.pbData.cast());
            }
        }
    }
}

pub(super) fn prepare_directory(local: &Path, directory: &Path) -> Result<(), StoreError> {
    const REPARSE_POINT: u32 = 0x400;
    // Inherit the Windows profile ACL and reject redirected application directories and files.
    for path in [
        local,
        directory.parent().ok_or(StoreError::LocalEnvironment)?,
        directory,
    ] {
        match fs::create_dir(path) {
            Ok(()) => {}
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
            Err(_) => return Err(StoreError::LocalEnvironment),
        }
        let info = fs::symlink_metadata(path).map_err(|_| StoreError::LocalEnvironment)?;
        if !info.is_dir() || info.file_attributes() & REPARSE_POINT != 0 {
            return Err(StoreError::LocalEnvironment);
        }
    }
    for name in [
        "cases.sqlite3",
        "cases.sqlite3-journal",
        "cases.sqlite3-wal",
        "cases.sqlite3-shm",
        "cases.exports-lock",
    ] {
        match fs::symlink_metadata(directory.join(name)) {
            Ok(info) if info.is_file() && info.file_attributes() & REPARSE_POINT == 0 => {}
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            _ => return Err(StoreError::LocalEnvironment),
        }
    }
    Ok(())
}
