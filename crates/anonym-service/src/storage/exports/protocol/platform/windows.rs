use crate::files;
use std::{
    ffi::{OsStr, c_void},
    fs::{File, OpenOptions},
    io,
    mem::{offset_of, size_of},
    os::windows::{
        ffi::OsStrExt,
        fs::{MetadataExt, OpenOptionsExt},
        io::{AsRawHandle, FromRawHandle},
    },
    path::Path,
    ptr::null_mut,
};
use windows_sys::Win32::{
    Foundation::{GENERIC_READ, GENERIC_WRITE, INVALID_HANDLE_VALUE, LocalFree},
    Security::{
        Authorization::{ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1},
        SECURITY_ATTRIBUTES,
    },
    Storage::FileSystem::{
        CREATE_NEW, CreateFileW, DELETE, FILE_ATTRIBUTE_NORMAL, FILE_ATTRIBUTE_REPARSE_POINT,
        FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT, FILE_FLAG_WRITE_THROUGH,
        FILE_LIST_DIRECTORY, FILE_RENAME_INFO, FILE_SHARE_READ, FILE_SHARE_WRITE, FileRenameInfo,
        GetVolumeInformationByHandleW, SetFileInformationByHandle,
    },
};

/// Closing the unshared handle releases it: no other process inherits it.
pub(in crate::storage::exports::protocol) type Lock = File;

pub(in crate::storage::exports::protocol) fn acquire_lock(path: &Path) -> io::Result<Lock> {
    let file = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .share_mode(0)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
        .open(path)?;
    files::identity(&file)?;
    if !file.metadata()?.is_file() {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    Ok(file)
}

pub(in crate::storage::exports::protocol) struct Directory {
    _ancestors: Vec<File>,
}

impl Directory {
    pub(in crate::storage::exports::protocol) fn stamp(&self) -> io::Result<super::Stamp> {
        super::stamp(self._ancestors.last().ok_or(io::ErrorKind::InvalidInput)?)
    }

    pub(in crate::storage::exports::protocol) fn pin(path: &Path) -> io::Result<Self> {
        files::validate_local(path, false).map_err(|_| io::ErrorKind::InvalidInput)?;
        let mut ancestors: Vec<_> = path.ancestors().collect();
        ancestors.reverse();
        let mut handles = Vec::new();
        for ancestor in ancestors {
            // Exclude delete sharing while resolving the remaining path components.
            let handle = OpenOptions::new()
                .access_mode(FILE_LIST_DIRECTORY)
                .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE)
                .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT)
                .open(ancestor)?;
            let info = handle.metadata()?;
            if !info.is_dir() || info.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
                return Err(io::ErrorKind::InvalidInput.into());
            }
            handles.push(handle);
        }
        let directory = handles.last().ok_or(io::ErrorKind::InvalidInput)?;
        let mut name = [0; 16];
        let result = unsafe {
            GetVolumeInformationByHandleW(
                directory.as_raw_handle(),
                null_mut(),
                0,
                null_mut(),
                null_mut(),
                null_mut(),
                name.as_mut_ptr(),
                name.len() as u32,
            )
        };
        if result == 0 {
            return Err(io::Error::last_os_error());
        }
        if name[..5] != [78, 84, 70, 83, 0] {
            return Err(io::ErrorKind::Unsupported.into());
        }
        Ok(Self {
            _ancestors: handles,
        })
    }
}

pub(in crate::storage::exports::protocol) fn open_stage(
    path: &Path,
    create: bool,
) -> io::Result<File> {
    let access = GENERIC_READ | GENERIC_WRITE | DELETE;
    let flags = FILE_FLAG_OPEN_REPARSE_POINT | FILE_FLAG_WRITE_THROUGH;
    if !create {
        files::validate_local(path, false).map_err(|_| io::ErrorKind::InvalidInput)?;
        return OpenOptions::new()
            .access_mode(access)
            .share_mode(FILE_SHARE_READ)
            .custom_flags(flags)
            .open(path);
    }

    // Protected DACL. The file retains it when renamed into the final directory entry.
    let sddl: Vec<_> = OsStr::new("D:P(A;;FA;;;OW)(A;;FA;;;SY)")
        .encode_wide()
        .chain([0])
        .collect();
    let mut descriptor = null_mut();
    let result = unsafe {
        ConvertStringSecurityDescriptorToSecurityDescriptorW(
            sddl.as_ptr(),
            SDDL_REVISION_1,
            &mut descriptor,
            null_mut(),
        )
    };
    if result == 0 {
        return Err(io::Error::last_os_error());
    }
    let security = SECURITY_ATTRIBUTES {
        nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
        lpSecurityDescriptor: descriptor,
        bInheritHandle: 0,
    };
    let path: Vec<_> = path.as_os_str().encode_wide().chain([0]).collect();
    let handle = unsafe {
        CreateFileW(
            path.as_ptr(),
            access,
            FILE_SHARE_READ,
            &security,
            CREATE_NEW,
            flags | FILE_ATTRIBUTE_NORMAL,
            null_mut(),
        )
    };
    let result = if handle == INVALID_HANDLE_VALUE {
        Err(io::Error::last_os_error())
    } else {
        Ok(unsafe { File::from_raw_handle(handle) })
    };
    unsafe { LocalFree(descriptor) };
    result
}

pub(in crate::storage::exports::protocol) fn publish(
    file: &File,
    _temporary: &Path,
    destination: &Path,
    _directory: &Directory,
    replace: bool,
) -> io::Result<()> {
    // The pinned ancestors prevent path substitution. The source of the rename is the open
    // file object. Unless a replacement was confirmed, the kernel checks destination absence
    // inside the rename itself; either way the name holds one whole file or the other.
    let name: Vec<_> = destination.as_os_str().encode_wide().chain([0]).collect();
    let name_bytes = (name.len() - 1) * size_of::<u16>();
    let total = (offset_of!(FILE_RENAME_INFO, FileName) + name.len() * size_of::<u16>())
        .max(size_of::<FILE_RENAME_INFO>());
    let mut buffer = vec![0usize; total.div_ceil(size_of::<usize>())];
    let info = buffer.as_mut_ptr().cast::<FILE_RENAME_INFO>();
    unsafe {
        (*info).FileNameLength = name_bytes as u32;
        // Zero-initialized RootDirectory.
        (*info).Anonymous.ReplaceIfExists = replace;
        std::ptr::copy_nonoverlapping(name.as_ptr(), (*info).FileName.as_mut_ptr(), name.len());
        if SetFileInformationByHandle(
            file.as_raw_handle(),
            FileRenameInfo,
            info.cast::<c_void>(),
            total as u32,
        ) == 0
        {
            return Err(io::Error::last_os_error());
        }
    }
    file.sync_all()
}

/// Fails when another program holds the file without allowing its removal.
pub(in crate::storage::exports::protocol) fn check_replaceable(path: &Path) -> io::Result<()> {
    OpenOptions::new()
        .access_mode(DELETE)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
        .open(path)
        .map(drop)
}
