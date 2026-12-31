#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Error {
    UnsupportedFile,
    InvalidSelection,
    ReadFailed,
    FileTooLarge,
    ExportFailed,
    LocalPathRequired,
    OriginalDestination,
    DestinationChanged,
    ArtifactChanged,
    Integrity,
}
use std::{
    fs::{self, File, OpenOptions},
    io::{self, Read, Seek, Write},
    path::{Path, PathBuf},
    time::SystemTime,
};

pub const MAX_INPUT: usize = 1024 * 1024;

#[derive(Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(crate) struct Identity(u64, u64);

#[derive(Clone)]
pub struct Source {
    pub(crate) path: PathBuf,
    pub(crate) identity: Identity,
}

impl Source {
    /// A text typed in the application: no file stands behind it, and the name
    /// is never opened.
    #[cfg(feature = "nominal-dictionary")]
    pub(crate) fn in_memory() -> Self {
        Self {
            path: PathBuf::from("message.txt"),
            identity: Identity(0, 0),
        }
    }
}

pub struct Exported {
    path: PathBuf,
    identity: Identity,
}

#[derive(PartialEq, Eq)]
pub struct Destination {
    pub(crate) path: PathBuf,
    existing: Option<(Identity, u64, SystemTime)>,
}

impl Destination {
    pub fn exists(&self) -> bool {
        self.existing.is_some()
    }

    #[cfg(any(windows, all(test, target_os = "linux")))]
    pub(crate) fn identity(&self) -> Option<Identity> {
        self.existing.map(|(identity, _, _)| identity)
    }

    /// Same file, size and date as when it was inspected.
    #[cfg(any(windows, all(test, target_os = "linux")))]
    pub(crate) fn is_unchanged(&self) -> Result<bool, Error> {
        let extension = self
            .path
            .extension()
            .and_then(|extension| extension.to_str())
            .ok_or(Error::UnsupportedFile)?;
        Ok(inspect_destination_with_extension(&self.path, std::iter::empty(), extension)? == *self)
    }
}

#[cfg(any(windows, all(test, target_os = "linux")))]
pub(crate) fn identity_of(path: &Path) -> io::Result<Identity> {
    identity(&open_read(path)?)
}

impl Source {
    pub fn directory(&self) -> &Path {
        self.path.parent().expect("validated source file path")
    }
}

pub fn read_source(path: &Path) -> Result<(Source, Vec<u8>), Error> {
    read_document(path, "txt", MAX_INPUT)
}

pub(crate) fn read_docx_source(path: &Path) -> Result<(Source, Vec<u8>), Error> {
    read_document(path, "docx", anonym_docx::MAX_FILE_BYTES)
}

pub(crate) fn read_pdf_source(path: &Path) -> Result<(Source, Vec<u8>), Error> {
    read_document(path, "pdf", crate::pdf::MAX_INPUT)
}

#[cfg(feature = "ocr-preview")]
pub(crate) fn read_ocr_pdf_source(path: &Path) -> Result<(Source, Vec<u8>), Error> {
    read_document(path, "pdf", crate::pdf::MAX_OCR_INPUT)
}

/// Open a recording with the protections of a document, without reading it: the
/// handle goes to the process which decodes it.
#[cfg(feature = "audio")]
pub(crate) fn open_recording(
    path: &Path,
    extensions: &[&str],
    limit: u64,
) -> Result<(Source, File), Error> {
    if !extensions
        .iter()
        .any(|extension| require_extension(path, extension).is_ok())
    {
        return Err(Error::UnsupportedFile);
    }
    validate_local(path, false)?;
    let path = path.canonicalize().map_err(|_| Error::ReadFailed)?;
    validate_local(&path, false)?;
    let file = open_read(&path).map_err(|_| Error::ReadFailed)?;
    let metadata = file.metadata().map_err(|_| Error::ReadFailed)?;
    if !metadata.is_file() {
        return Err(Error::InvalidSelection);
    }
    if metadata.len() > limit {
        return Err(Error::FileTooLarge);
    }
    let identity = identity(&file).map_err(|_| Error::ReadFailed)?;
    Ok((Source { path, identity }, file))
}

fn read_document(path: &Path, extension: &str, limit: usize) -> Result<(Source, Vec<u8>), Error> {
    require_extension(path, extension)?;
    validate_local(path, false)?;
    let path = path.canonicalize().map_err(|_| Error::ReadFailed)?;
    validate_local(&path, false)?;
    let mut file = open_read(&path).map_err(|_| Error::ReadFailed)?;
    let metadata = file.metadata().map_err(|_| Error::ReadFailed)?;
    if !metadata.is_file() {
        return Err(Error::InvalidSelection);
    }
    if metadata.len() > limit as u64 {
        return Err(Error::FileTooLarge);
    }
    let identity = identity(&file).map_err(|_| Error::ReadFailed)?;
    let bytes = read_limited(&mut file, limit).map_err(|_| Error::ReadFailed)?;
    if bytes.len() > limit {
        return Err(Error::FileTooLarge);
    }
    Ok((Source { path, identity }, bytes))
}

pub fn inspect_destination<'a>(
    destination: &Path,
    sources: impl Iterator<Item = &'a Source>,
) -> Result<Destination, Error> {
    inspect_destination_with_extension(destination, sources, "txt")
}

pub(crate) fn inspect_destination_with_extension<'a>(
    destination: &Path,
    sources: impl Iterator<Item = &'a Source>,
    extension: &str,
) -> Result<Destination, Error> {
    require_extension(destination, extension)?;
    validate_local(destination, true)?;
    let (Some(parent), Some(filename)) = (destination.parent(), destination.file_name()) else {
        return Err(Error::InvalidSelection);
    };
    let directory = parent.canonicalize().map_err(|_| Error::ExportFailed)?;
    validate_local(&directory, false)?;
    let path = directory.join(filename);
    let existing = match fs::symlink_metadata(&path) {
        Ok(_) => {
            validate_local(&path, false)?;
            let file = open_read(&path).map_err(|_| Error::ExportFailed)?;
            let metadata = file.metadata().map_err(|_| Error::ExportFailed)?;
            if !metadata.is_file() {
                return Err(Error::InvalidSelection);
            }
            Some((
                identity(&file).map_err(|_| Error::ExportFailed)?,
                metadata.len(),
                metadata.modified().map_err(|_| Error::ExportFailed)?,
            ))
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => None,
        Err(_) => return Err(Error::ExportFailed),
    };
    for source in sources {
        if same_path(&source.path, &path)
            || existing
                .as_ref()
                .is_some_and(|(id, _, _)| *id == source.identity)
        {
            return Err(Error::OriginalDestination);
        }
    }
    Ok(Destination { path, existing })
}

pub fn publish<'a>(
    destination: Destination,
    sources: impl Iterator<Item = &'a Source>,
    bytes: &[u8],
) -> Result<Exported, Error> {
    let directory = destination.path.parent().expect("validated destination");
    let mut temporary = tempfile::Builder::new()
        .prefix(".pseudocraft-")
        .suffix(".tmp")
        .tempfile_in(directory)
        .map_err(|_| Error::ExportFailed)?;
    temporary
        .write_all(bytes)
        .map_err(|_| Error::ExportFailed)?;
    temporary
        .as_file()
        .sync_all()
        .map_err(|_| Error::ExportFailed)?;
    temporary.rewind().map_err(|_| Error::ExportFailed)?;
    if read_limited(temporary.as_file_mut(), bytes.len()).map_err(|_| Error::ExportFailed)? != bytes
    {
        return Err(Error::Integrity);
    }
    let identity = identity(temporary.as_file()).map_err(|_| Error::ExportFailed)?;
    // The same kind of file as was validated.
    let extension = destination
        .path
        .extension()
        .and_then(|e| e.to_str())
        .ok_or(Error::UnsupportedFile)?
        .to_ascii_lowercase();
    if inspect_destination_with_extension(&destination.path, sources, &extension)? != destination {
        return Err(Error::DestinationChanged);
    }
    // Replace the directory entry atomically after confirmation, without writing into its inode.
    if destination.exists() {
        temporary
            .persist(&destination.path)
            .map_err(|_| Error::ExportFailed)?;
    } else {
        temporary
            .persist_noclobber(&destination.path)
            .map_err(|error| {
                if error.error.kind() == io::ErrorKind::AlreadyExists {
                    Error::DestinationChanged
                } else {
                    Error::ExportFailed
                }
            })?;
    }
    Ok(Exported {
        path: destination.path,
        identity,
    })
}

impl Exported {
    // Hold the read handle while initiating Explorer or CF_HDROP on Windows.
    pub fn use_verified<T, E: From<Error>>(
        &self,
        bytes: &[u8],
        action: impl FnOnce(&Path) -> Result<T, E>,
    ) -> Result<T, E> {
        validate_local(&self.path, false).map_err(|_| Error::ArtifactChanged)?;
        let mut file = open_read(&self.path).map_err(|_| Error::ArtifactChanged)?;
        if identity(&file).map_err(|_| Error::ArtifactChanged)? != self.identity
            || read_limited(&mut file, bytes.len()).map_err(|_| Error::ArtifactChanged)? != bytes
        {
            return Err(Error::ArtifactChanged.into());
        }
        action(&self.path)
    }
}

fn require_extension(path: &Path, expected: &str) -> Result<(), Error> {
    if path
        .extension()
        .and_then(|extension| extension.to_str())
        .is_none_or(|extension| !extension.eq_ignore_ascii_case(expected))
    {
        return Err(Error::UnsupportedFile);
    }
    Ok(())
}

pub(crate) fn read_limited(file: &mut File, limit: usize) -> io::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    file.take(limit as u64 + 1).read_to_end(&mut bytes)?;
    Ok(bytes)
}

pub(crate) fn open_read(path: &Path) -> io::Result<File> {
    let mut options = OpenOptions::new();
    options.read(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        use windows_sys::Win32::Storage::FileSystem::{
            FILE_FLAG_OPEN_REPARSE_POINT, FILE_SHARE_READ,
        };
        options
            .share_mode(FILE_SHARE_READ)
            .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT);
    }
    options.open(path)
}

pub fn validate_local(path: &Path, new_leaf: bool) -> Result<(), Error> {
    use std::path::Component;
    if !path.is_absolute()
        || path
            .components()
            .any(|part| matches!(part, Component::ParentDir))
    {
        return Err(Error::InvalidSelection);
    }
    #[cfg(windows)]
    {
        use std::path::Prefix;
        use windows_sys::Win32::Storage::FileSystem::GetDriveTypeW;
        let drive = match path.components().next() {
            Some(Component::Prefix(prefix)) => match prefix.kind() {
                Prefix::Disk(letter) | Prefix::VerbatimDisk(letter) => letter,
                _ => return Err(Error::LocalPathRequired),
            },
            _ => return Err(Error::LocalPathRequired),
        };
        let root = [u16::from(drive), b':' as u16, b'\\' as u16, 0];
        // Fixed, removable and RAM drives are local. Network, unknown and absent drives are rejected.
        if !matches!(unsafe { GetDriveTypeW(root.as_ptr()) }, 2 | 3 | 6) {
            return Err(Error::LocalPathRequired);
        }
        for component in path.components().filter_map(|part| match part {
            Component::Normal(value) => Some(value),
            _ => None,
        }) {
            let value = component.to_str().ok_or(Error::InvalidSelection)?;
            let stem = value
                .split('.')
                .next()
                .unwrap_or_default()
                .trim_end()
                .to_ascii_uppercase();
            if value.ends_with([' ', '.'])
                || value.contains([':', '*', '?', '"', '<', '>', '|'])
                || matches!(
                    stem.as_str(),
                    "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
                )
                || (stem.starts_with("COM") || stem.starts_with("LPT"))
                    && matches!(
                        stem.get(3..),
                        Some(
                            "0" | "1"
                                | "2"
                                | "3"
                                | "4"
                                | "5"
                                | "6"
                                | "7"
                                | "8"
                                | "9"
                                | "¹"
                                | "²"
                                | "³"
                        )
                    )
            {
                return Err(Error::InvalidSelection);
            }
        }
    }
    let leaf = if new_leaf {
        path.parent().ok_or(Error::InvalidSelection)?
    } else {
        path
    };
    check_ancestors(leaf)
}

fn check_ancestors(path: &Path) -> Result<(), Error> {
    let ancestors: Vec<_> = path.ancestors().collect();
    for ancestor in ancestors.into_iter().rev() {
        let metadata = fs::symlink_metadata(ancestor).map_err(|error| match error.kind() {
            io::ErrorKind::NotFound => Error::ReadFailed,
            _ => Error::LocalPathRequired,
        })?;
        #[cfg(windows)]
        {
            use std::os::windows::fs::MetadataExt;
            use windows_sys::Win32::Storage::FileSystem::FILE_ATTRIBUTE_REPARSE_POINT;
            if metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
                return Err(Error::LocalPathRequired);
            }
        }
        if metadata.file_type().is_symlink() {
            return Err(Error::LocalPathRequired);
        }
    }
    Ok(())
}

#[cfg(windows)]
pub(crate) fn same_path(left: &Path, right: &Path) -> bool {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Globalization::{CSTR_EQUAL, CompareStringOrdinal};
    let left: Vec<_> = left.as_os_str().encode_wide().collect();
    let right: Vec<_> = right.as_os_str().encode_wide().collect();
    (unsafe {
        CompareStringOrdinal(
            left.as_ptr(),
            left.len() as i32,
            right.as_ptr(),
            right.len() as i32,
            1,
        )
    }) == CSTR_EQUAL
}

#[cfg(not(windows))]
pub(crate) fn same_path(left: &Path, right: &Path) -> bool {
    left == right
}

#[cfg(windows)]
pub(crate) fn identity(file: &File) -> io::Result<Identity> {
    use std::{mem::MaybeUninit, os::windows::io::AsRawHandle};
    use windows_sys::Win32::Storage::FileSystem::{
        BY_HANDLE_FILE_INFORMATION, FILE_ATTRIBUTE_REPARSE_POINT, GetFileInformationByHandle,
    };
    let mut result = MaybeUninit::<BY_HANDLE_FILE_INFORMATION>::uninit();
    if unsafe { GetFileInformationByHandle(file.as_raw_handle(), result.as_mut_ptr()) } == 0 {
        return Err(io::Error::last_os_error());
    }
    let info = unsafe { result.assume_init() };
    if info.dwFileAttributes & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
        return Err(io::Error::from(io::ErrorKind::InvalidInput));
    }
    Ok(Identity(
        u64::from(info.dwVolumeSerialNumber),
        (u64::from(info.nFileIndexHigh) << 32) | u64::from(info.nFileIndexLow),
    ))
}

#[cfg(unix)]
pub(crate) fn identity(file: &File) -> io::Result<Identity> {
    use std::os::unix::fs::MetadataExt;
    let metadata = file.metadata()?;
    Ok(Identity(metadata.dev(), metadata.ino()))
}

/// The space the current user may still fill where `path` is, when the system
/// says it.
pub fn free_bytes(path: &Path) -> Option<u64> {
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStrExt;
        use windows_sys::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
        let wide: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
        let mut free = 0;
        let none = std::ptr::null_mut();
        // SAFETY: a terminated path and one valid output; the others are null.
        let done = unsafe { GetDiskFreeSpaceExW(wide.as_ptr(), &mut free, none, none) };
        (done != 0).then_some(free)
    }
    #[cfg(not(windows))]
    {
        let _ = path;
        None
    }
}
