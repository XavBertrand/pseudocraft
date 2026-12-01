use super::Error;
use anonym_service::files;
use std::path::Path;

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
