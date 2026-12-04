//! Experimental MSVC x64 loading of one exact, allowlisted public DLL.
use libloading::Library;
use std::{
    fs::OpenOptions,
    os::windows::fs::{MetadataExt, OpenOptionsExt},
    path::{Component, Path, Prefix},
};

use crate::{Failure, sha256_matches_library};

const PDFIUM_SHA256: &str = "42d87f68957d745ce9377dfb1d8d63691e19082a7ec29ff421d22779d3142b29";
const FILE_SHARE_READ: u32 = 0x0000_0001;
const FILE_FLAG_OPEN_REPARSE_POINT: u32 = 0x0020_0000;
const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x0000_0400;
const LOAD_LIBRARY_SEARCH_SYSTEM32: u32 = 0x0000_0800;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn SetDefaultDllDirectories(directory_flags: u32) -> i32;
}

pub(crate) fn open_library(path: &Path) -> Result<Library, Failure> {
    // No relative, drive-relative, UNC or device path. The offline test runner
    // stages this file in a private local test directory, not beside the PDF.
    if !path.is_absolute()
        || !matches!(
            path.components().next(),
            Some(Component::Prefix(prefix))
                if matches!(prefix.kind(), Prefix::Disk(_) | Prefix::VerbatimDisk(_))
        )
        || path.file_name().is_none_or(|name| name != "pdfium.dll")
    {
        return Err(Failure::LibraryPin);
    }
    let mut pin = OpenOptions::new()
        .read(true)
        .share_mode(FILE_SHARE_READ)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
        .open(path)
        .map_err(|_| Failure::LibraryPin)?;
    if !pin
        .metadata()
        .is_ok_and(|m| m.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT == 0)
        || !sha256_matches_library(&mut pin, PDFIUM_SHA256)
    {
        return Err(Failure::LibraryPin);
    }
    // SAFETY: a documented Win32 process loader policy. The process is a
    // one-document research worker, never the main desktop process.
    if unsafe { SetDefaultDllDirectories(LOAD_LIBRARY_SEARCH_SYSTEM32) } == 0 {
        return Err(Failure::LibraryLoad);
    }
    // SAFETY: file bytes pinned above; keep the no-write/no-delete handle
    // throughout the load. The caller must stage the DLL in a non-swappable
    // directory; this check does not defend against an untrusted parent path
    // replacement. Audited direct imports are Windows system libraries only;
    // no current directory, application directory, PATH, or other search dir.
    let loaded = unsafe {
        libloading::os::windows::Library::load_with_flags(path, LOAD_LIBRARY_SEARCH_SYSTEM32)
    }
    .map_err(|_| Failure::LibraryLoad)?;
    drop(pin);
    Ok(loaded.into())
}
