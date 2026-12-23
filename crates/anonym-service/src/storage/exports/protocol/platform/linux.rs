//! Test implementation on Linux. Production storage is Windows-only.
use crate::files;
use std::{
    ffi::CString,
    fs::{File, OpenOptions},
    io,
    os::{
        fd::AsRawFd,
        unix::{ffi::OsStrExt, fs::OpenOptionsExt},
    },
    path::Path,
};

pub(in crate::storage::exports::protocol) fn acquire_lock(path: &Path) -> io::Result<File> {
    let file = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .mode(0o600)
        .custom_flags(libc::O_NOFOLLOW)
        .open(path)?;
    if unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } != 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(file)
}

pub(in crate::storage::exports::protocol) struct Directory(File);

impl Directory {
    pub(in crate::storage::exports::protocol) fn stamp(&self) -> io::Result<super::Stamp> {
        super::stamp(&self.0)
    }

    pub(in crate::storage::exports::protocol) fn pin(path: &Path) -> io::Result<Self> {
        files::validate_local(path, false).map_err(|_| io::ErrorKind::InvalidInput)?;
        OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_DIRECTORY | libc::O_NOFOLLOW)
            .open(path)
            .map(Self)
    }
}

pub(in crate::storage::exports::protocol) fn open_stage(
    path: &Path,
    create: bool,
) -> io::Result<File> {
    OpenOptions::new()
        .read(true)
        .write(true)
        .create_new(create)
        .mode(0o600)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)
}

pub(in crate::storage::exports::protocol) fn publish(
    _: &File,
    temporary: &Path,
    destination: &Path,
    directory: &Directory,
    replace: bool,
) -> io::Result<()> {
    let basename = |path: &Path| {
        CString::new(
            path.file_name()
                .ok_or(io::ErrorKind::InvalidInput)?
                .as_bytes(),
        )
        .map_err(io::Error::other)
    };
    let temporary = basename(temporary)?;
    let destination = basename(destination)?;
    let fd = directory.0.as_raw_fd();
    if unsafe {
        libc::renameat2(
            fd,
            temporary.as_ptr(),
            fd,
            destination.as_ptr(),
            if replace { 0 } else { libc::RENAME_NOREPLACE },
        )
    } != 0
    {
        return Err(io::Error::last_os_error());
    }
    directory.0.sync_all()
}

pub(in crate::storage::exports::protocol) fn check_replaceable(_: &Path) -> io::Result<()> {
    Ok(())
}
