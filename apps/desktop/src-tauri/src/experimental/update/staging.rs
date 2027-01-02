//! Prepares a verified release in `_mise-a-jour`, on the same volume as the
//! application. `pret` is written last; without it nothing there is used.
use super::{
    Error, Installation,
    archive::{self, Limits},
    manifest::Manifest,
    transfer::Origin,
};
use std::{
    fs::{self, File, Metadata, TryLockError},
    io::{self, Write},
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
};

pub(super) const WORK: &str = "_mise-a-jour";
pub(super) const READY: &str = "pret";
pub(super) const TRIAL: &str = "essai";
pub(super) const APPLICATION_NEXT: &str = "nouveau";
pub(super) const ROOT_NEXT: &str = "racine";
pub(super) const DOWNLOAD: &str = "telechargement.zip";
// Written by the launcher or by the application once it runs.
pub(super) const APPLICATION_PREVIOUS: &str = "ancien";
pub(super) const LAUNCHED: &str = "lance";
pub(super) const CONFIRMED: &str = "confirme";
pub(super) const REFUSED: &str = "refuse";
pub(super) const LOCK: &str = "verrou";

/// Downloads and unpacks the release of a verified description. Any failure or
/// cancellation leaves no preparation, and the application untouched.
pub(super) fn prepare(
    installation: &Installation,
    origin: &Origin,
    manifest: &Manifest,
    limits: Limits,
    cancel: &AtomicBool,
    progress: &mut dyn FnMut(u64, u64),
) -> Result<(), Error> {
    let work = work_folder(&installation.root)?;
    // Held to the end: one preparation at a time, across instances.
    let _lock = lock(&work)?;
    // `ancien`, `confirme` and `refuse` belong to the launcher, like this one.
    if look(&work.join(TRIAL))?.is_some() {
        return Err(Error::TrialPending);
    }
    // Refuse a read-only folder before downloading anything.
    tempfile::NamedTempFile::new_in(&installation.root)
        .map_err(|_| Error::NotWritable)?
        .close()?;
    discard(&work)?;
    let result = stage(&work, origin, manifest, limits, cancel, progress);
    if result.is_err() {
        // The first error is the one to report.
        let _ = discard(&work);
    }
    result
}

fn stage(
    work: &Path,
    origin: &Origin,
    manifest: &Manifest,
    limits: Limits,
    cancel: &AtomicBool,
    progress: &mut dyn FnMut(u64, u64),
) -> Result<(), Error> {
    let download = work.join(DOWNLOAD);
    let mut file = File::options()
        .read(true)
        .write(true)
        .create_new(true)
        .open(&download)?;
    origin.large(
        &origin.asset(manifest.version, &manifest.file),
        manifest.size,
        &manifest.sha256,
        &mut file,
        cancel,
        progress,
    )?;
    // The signed digest is checked: only now is the ZIP parsed.
    archive::extract(
        file,
        &work.join(APPLICATION_NEXT),
        &work.join(ROOT_NEXT),
        limits,
        cancel,
    )?;
    remove(&download)?;
    if cancel.load(Ordering::Relaxed) {
        return Err(Error::Cancelled);
    }
    let mut ready = tempfile::NamedTempFile::new_in(work)?;
    ready.write_all(manifest.version.to_string().as_bytes())?;
    ready.as_file().sync_all()?;
    ready
        .persist(work.join(READY))
        .map_err(|error| Error::from(error.error))?;
    Ok(())
}

pub(super) fn work_folder(root: &Path) -> Result<PathBuf, Error> {
    if !look(root)?.is_some_and(|metadata| metadata.is_dir()) {
        return Err(Error::Disk);
    }
    let work = root.join(WORK);
    match fs::create_dir(&work) {
        Ok(()) => {}
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
        Err(error) => return Err(error.into()),
    }
    if !look(&work)?.is_some_and(|metadata| metadata.is_dir()) {
        return Err(Error::UnsafeFolder);
    }
    Ok(work)
}

pub(super) fn lock(work: &Path) -> Result<File, Error> {
    let path = work.join(LOCK);
    look(&path)?;
    let file = File::options()
        .write(true)
        .create(true)
        .truncate(false)
        .open(path)?;
    match file.try_lock() {
        Ok(()) => Ok(file),
        Err(TryLockError::WouldBlock) => Err(Error::Busy),
        Err(TryLockError::Error(error)) => Err(error.into()),
    }
}

/// Removes what a preparation owns, `pret` first so that an interruption never
/// leaves it over an incomplete folder.
fn discard(work: &Path) -> Result<(), Error> {
    for name in [READY, APPLICATION_NEXT, ROOT_NEXT, DOWNLOAD] {
        remove(&work.join(name))?;
    }
    Ok(())
}

/// The metadata of a plain file or folder. A link or junction is refused.
pub(super) fn look(path: &Path) -> Result<Option<Metadata>, Error> {
    let metadata = match fs::symlink_metadata(path) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error.into()),
    };
    // On Windows this is any name surrogate, junctions and mount points
    // included, but not the tags of cloud folders such as OneDrive's.
    if metadata.file_type().is_symlink() {
        return Err(Error::UnsafeFolder);
    }
    Ok(Some(metadata))
}

/// Removes a file or a tree, and nothing at all if it holds a link.
pub(super) fn remove(path: &Path) -> Result<(), Error> {
    let Some(metadata) = look(path)? else {
        return Ok(());
    };
    if !metadata.is_dir() {
        return Ok(fs::remove_file(path)?);
    }
    let mut folders = vec![path.to_path_buf()];
    while let Some(folder) = folders.pop() {
        for entry in fs::read_dir(folder)? {
            let entry = entry?.path();
            if look(&entry)?.is_some_and(|metadata| metadata.is_dir()) {
                folders.push(entry);
            }
        }
    }
    // `remove_dir_all` does not follow links either.
    Ok(fs::remove_dir_all(path)?)
}
