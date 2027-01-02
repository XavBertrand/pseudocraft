//! Updates of the portable build, from the official GitHub releases: search,
//! bounded transfer, then staging beside the application. The launcher swaps
//! the folders later, see `startup`; nothing here touches `_application`.
// The commands consume the search and preparation; the expectation then fails
// and goes.
#![cfg_attr(
    not(test),
    expect(dead_code, reason = "the update commands are not written yet")
)]

mod archive;
mod manifest;
mod release;
mod staging;
mod startup;
mod transfer;

pub(super) use startup::{confirm_start, handed_over};
use std::{
    io,
    path::{Path, PathBuf},
};

const APPLICATION: &str = "_application";
const LAUNCHER: &str = "PseudoCraft.exe";

/// What the interface may be told: never a path, a response or a system error.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Error {
    /// This build holds no public key.
    Unavailable,
    Network,
    /// The release list could not be understood.
    Response,
    /// The download is not what was signed.
    Integrity,
    Archive,
    NotWritable,
    DiskFull,
    Disk,
    /// A link where a plain folder or file is expected.
    UnsafeFolder,
    /// A version is still being tried: it must start before another is staged.
    TrialPending,
    Busy,
    Cancelled,
}

impl From<io::Error> for Error {
    fn from(error: io::Error) -> Self {
        match error.kind() {
            io::ErrorKind::StorageFull | io::ErrorKind::QuotaExceeded => Self::DiskFull,
            io::ErrorKind::PermissionDenied | io::ErrorKind::ReadOnlyFilesystem => {
                Self::NotWritable
            }
            _ => Self::Disk,
        }
    }
}

/// A portable installation, the only kind which can be updated. Without one,
/// no request is ever made.
pub(super) struct Installation {
    root: PathBuf,
}

impl Installation {
    /// `executable` must be in `_application`, beside the launcher.
    pub(super) fn of(executable: &Path) -> Option<Self> {
        let application = executable.parent()?;
        if !application.file_name()?.eq_ignore_ascii_case(APPLICATION) {
            return None;
        }
        let root = application.parent()?;
        root.join(LAUNCHER).is_file().then(|| Self {
            root: root.to_path_buf(),
        })
    }
}

#[cfg(test)]
mod startup_tests;
#[cfg(test)]
mod test_support;
#[cfg(test)]
mod tests;
