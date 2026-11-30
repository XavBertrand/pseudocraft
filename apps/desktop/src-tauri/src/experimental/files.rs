use super::Error;
use std::{
    fs::{self, File, OpenOptions},
    io::{self, Read, Seek, Write},
    path::{Path, PathBuf},
};

pub const MAX_INPUT: usize = 1024 * 1024;

#[derive(PartialEq, Eq)]
struct Identity(u64, u64);

pub struct Source {
    path: PathBuf,
    identity: Identity,
}

pub struct Exported {
    path: PathBuf,
    identity: Identity,
}

impl Source {
    pub fn directory(&self) -> &Path {
        self.path.parent().expect("validated source file path")
    }
}

pub fn read_source(path: &Path) -> Result<(Source, Vec<u8>), Error> {
    require_txt(path)?;
    validate_local(path, false)?;
    let path = path.canonicalize().map_err(|_| Error::ReadFailed)?;
    validate_local(&path, false)?;
    let mut file = open_read(&path).map_err(|_| Error::ReadFailed)?;
    let metadata = file.metadata().map_err(|_| Error::ReadFailed)?;
    if !metadata.is_file() {
        return Err(Error::InvalidSelection);
    }
    if metadata.len() > MAX_INPUT as u64 {
        return Err(Error::FileTooLarge);
    }
    let identity = identity(&file).map_err(|_| Error::ReadFailed)?;
    let bytes = read_limited(&mut file, MAX_INPUT).map_err(|_| Error::ReadFailed)?;
    if bytes.len() > MAX_INPUT {
        return Err(Error::FileTooLarge);
    }
    Ok((Source { path, identity }, bytes))
}

pub fn publish(source: &Source, destination: &Path, bytes: &[u8]) -> Result<Exported, Error> {
    require_txt(destination)?;
    validate_local(destination, true)?;
    let (Some(parent), Some(filename)) = (destination.parent(), destination.file_name()) else {
        return Err(Error::InvalidSelection);
    };
    let directory = parent.canonicalize().map_err(|_| Error::ExportFailed)?;
    validate_local(&directory, false)?;
    let dest = directory.join(filename);
    if same_path(&source.path, &dest) {
        return Err(Error::OriginalDestination);
    }
    match fs::symlink_metadata(&dest) {
        Ok(_) => {
            // Existing destinations are forbidden. Report an original hard link explicitly.
            if open_read(&dest)
                .and_then(|file| identity(&file))
                .ok()
                .as_ref()
                == Some(&source.identity)
            {
                return Err(Error::OriginalDestination);
            }
            return Err(Error::DestinationExists);
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(_) => return Err(Error::ExportFailed),
    }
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
    // Destination creation is the final operation. On Windows the same-directory move
    // uses no replace flag and preserves the identity established above.
    temporary.persist_noclobber(&dest).map_err(|error| {
        if error.error.kind() == io::ErrorKind::AlreadyExists {
            Error::DestinationExists
        } else {
            Error::ExportFailed
        }
    })?;
    Ok(Exported {
        path: dest,
        identity,
    })
}

impl Exported {
    // Hold the read handle while initiating Explorer or CF_HDROP on Windows.
    pub fn use_verified<T>(
        &self,
        bytes: &[u8],
        action: impl FnOnce(&Path) -> Result<T, Error>,
    ) -> Result<T, Error> {
        validate_local(&self.path, false).map_err(|_| Error::ArtifactChanged)?;
        let mut file = open_read(&self.path).map_err(|_| Error::ArtifactChanged)?;
        if identity(&file).map_err(|_| Error::ArtifactChanged)? != self.identity
            || read_limited(&mut file, bytes.len()).map_err(|_| Error::ArtifactChanged)? != bytes
        {
            return Err(Error::ArtifactChanged);
        }
        action(&self.path)
    }
}

fn require_txt(path: &Path) -> Result<(), Error> {
    if path
        .extension()
        .and_then(|extension| extension.to_str())
        .is_none_or(|extension| !extension.eq_ignore_ascii_case("txt"))
    {
        return Err(Error::UnsupportedFile);
    }
    Ok(())
}

fn read_limited(file: &mut File, limit: usize) -> io::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    file.take(limit as u64 + 1).read_to_end(&mut bytes)?;
    Ok(bytes)
}

fn open_read(path: &Path) -> io::Result<File> {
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

pub(super) fn validate_local(path: &Path, new_leaf: bool) -> Result<(), Error> {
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
fn same_path(left: &Path, right: &Path) -> bool {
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
fn same_path(left: &Path, right: &Path) -> bool {
    left == right
}

#[cfg(windows)]
fn identity(file: &File) -> io::Result<Identity> {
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
fn identity(file: &File) -> io::Result<Identity> {
    use std::os::unix::fs::MetadataExt;
    let metadata = file.metadata()?;
    Ok(Identity(metadata.dev(), metadata.ino()))
}
