use crate::files::{self, Identity};
use serde::{Deserialize, Serialize};
use std::{
    fs::{self, File},
    io,
    path::Path,
    time::SystemTime,
};

#[cfg(windows)]
mod windows;
#[cfg(windows)]
pub(super) use windows::{Directory, Lock, acquire_lock, check_replaceable, open_stage, publish};

#[cfg(all(test, target_os = "linux"))]
mod linux;
#[cfg(all(test, target_os = "linux"))]
pub(super) use linux::{Directory, Lock, acquire_lock, check_replaceable, open_stage, publish};

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Stamp {
    id: Identity,
    created: SystemTime,
}

impl Stamp {
    pub(super) fn matches_after_rename(self, actual: Self) -> bool {
        // NTFS can transfer a deleted destination's creation time to the renamed file.
        // The NTFS file ID (including its sequence number) survives the rename.
        if cfg!(windows) {
            self.id == actual.id
        } else {
            self == actual
        }
    }
}

pub(super) fn stamp(file: &File) -> io::Result<Stamp> {
    let metadata = file.metadata()?;
    Ok(Stamp {
        id: files::identity(file)?,
        created: metadata.created()?,
    })
}

pub(super) fn open_stage_read(path: &Path) -> io::Result<File> {
    let mut options = fs::OpenOptions::new();
    options.read(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        use windows_sys::Win32::Storage::FileSystem::{
            FILE_FLAG_OPEN_REPARSE_POINT, FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE,
        };
        // This read-only handle must share the access already requested by our writer.
        options
            .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE)
            .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT);
    }
    #[cfg(all(test, target_os = "linux"))]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    }
    options.open(path)
}

pub(super) fn open_final(path: &Path) -> io::Result<Option<File>> {
    match fs::symlink_metadata(path) {
        Ok(metadata) if metadata.is_file() && files::validate_local(path, false).is_ok() => {
            files::open_read(path).map(Some)
        }
        Ok(_) => Err(io::ErrorKind::InvalidInput.into()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}
