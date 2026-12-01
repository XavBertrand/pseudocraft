use super::Error;
use anonym_service::files;
pub(super) use files::{Destination, MAX_INPUT, Source};
use std::path::Path;

pub(super) struct Exported(files::Exported);

impl Exported {
    pub fn use_verified<T>(
        &self,
        bytes: &[u8],
        action: impl FnOnce(&Path) -> Result<T, Error>,
    ) -> Result<T, Error> {
        self.0.use_verified(bytes, action)
    }
}

pub(super) fn read_source(path: &Path) -> Result<(Source, Vec<u8>), Error> {
    Ok(files::read_source(path)?)
}

pub(super) fn inspect_destination<'a>(
    path: &Path,
    sources: impl Iterator<Item = &'a Source>,
) -> Result<Destination, Error> {
    Ok(files::inspect_destination(path, sources)?)
}

pub(super) fn publish<'a>(
    destination: Destination,
    sources: impl Iterator<Item = &'a Source>,
    bytes: &[u8],
) -> Result<Exported, Error> {
    Ok(Exported(files::publish(destination, sources, bytes)?))
}

pub(super) fn validate_local(path: &Path, new_leaf: bool) -> Result<(), Error> {
    Ok(files::validate_local(path, new_leaf)?)
}

impl From<files::Error> for Error {
    fn from(error: files::Error) -> Self {
        match error {
            files::Error::UnsupportedFile => Self::UnsupportedFile,
            files::Error::InvalidSelection => Self::InvalidSelection,
            files::Error::ReadFailed => Self::ReadFailed,
            files::Error::FileTooLarge => Self::FileTooLarge,
            files::Error::ExportFailed => Self::ExportFailed,
            files::Error::LocalPathRequired => Self::LocalPathRequired,
            files::Error::OriginalDestination => Self::OriginalDestination,
            files::Error::DestinationChanged => Self::DestinationChanged,
            files::Error::ArtifactChanged => Self::ArtifactChanged,
            files::Error::Integrity => Self::Integrity,
        }
    }
}
