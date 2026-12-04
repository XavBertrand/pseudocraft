//! Fresh AppContainer profile and minimal child environment.
use super::{Failure, last, ok, wide};
use std::{
    ffi::{OsStr, OsString},
    os::windows::ffi::OsStringExt,
    path::{Path, PathBuf},
    ptr::{null, null_mut},
};
use windows_sys::Win32::{
    Foundation::LocalFree,
    Security::{
        Authorization::ConvertSidToStringSidW,
        FreeSid,
        Isolation::{
            CreateAppContainerProfile, DeleteAppContainerProfile, GetAppContainerFolderPath,
        },
        PSID,
    },
    System::{Com::CoTaskMemFree, SystemInformation::GetWindowsDirectoryW},
};

fn profile_local_dir(path: &Path, unique: &OsStr) -> bool {
    use std::path::{Component, Prefix};

    let local_volume = matches!(
        path.components().next(),
        Some(Component::Prefix(prefix))
            if matches!(prefix.kind(), Prefix::Disk(_) | Prefix::VerbatimDisk(_))
    );
    let equals = |value: &OsStr, expected: &OsStr| {
        value
            .to_string_lossy()
            .eq_ignore_ascii_case(&expected.to_string_lossy())
    };
    let parent = path.parent();
    path.is_absolute()
        && local_volume
        && !path
            .components()
            .any(|c| matches!(c, Component::ParentDir | Component::CurDir))
        && path
            .file_name()
            .is_some_and(|v| equals(v, OsStr::new("AC")))
        && parent
            .and_then(Path::file_name)
            .is_some_and(|v| equals(v, unique))
        && parent
            .and_then(Path::parent)
            .and_then(Path::file_name)
            .is_some_and(|v| equals(v, OsStr::new("Packages")))
}

pub(super) fn environment_block(system_root: &Path, local: &Path) -> Result<Vec<u16>, Failure> {
    let temp = local.join("Temp");
    // Ordered by key using Windows' case-insensitive environment ordering.
    // Never inherit the broker's PATH, USERPROFILE, tokens or other variables.
    let mut result = Vec::new();
    for (key, value) in [
        ("LOCALAPPDATA=", local),
        ("SystemRoot=", system_root),
        ("TEMP=", temp.as_path()),
        ("TMP=", temp.as_path()),
    ] {
        let mut item = OsString::from(key);
        item.push(value);
        result.extend(wide(&item)?);
    }
    result.push(0);
    if result.len() > 32767 {
        return Err(Failure::Protocol);
    }
    Ok(result)
}

pub(crate) fn windows_dir() -> Result<PathBuf, Failure> {
    let mut buf = vec![0_u16; 32768];
    let len = unsafe { GetWindowsDirectoryW(buf.as_mut_ptr(), buf.len() as u32) } as usize;
    if len == 0 || len >= buf.len() {
        return Err(last("windows_directory"));
    }
    Ok(PathBuf::from(OsString::from_wide(&buf[..len])))
}

pub(crate) struct Profile {
    name: Vec<u16>,
    pub(super) sid: PSID,
}

impl Profile {
    pub(crate) fn create(unique: &str) -> Result<Self, Failure> {
        let name = wide(OsStr::new(unique))?;
        let label = wide(OsStr::new("PseudoCraft PDF sandbox"))?;
        let mut sid = null_mut();
        let code = unsafe {
            CreateAppContainerProfile(
                name.as_ptr(),
                label.as_ptr(),
                label.as_ptr(),
                null(),
                0,
                &mut sid,
            )
        };
        // The name is unique. Never reuse an earlier profile with possibly
        // different network or access settings.
        if code < 0 {
            return Err(Failure::Profile(code));
        }
        if sid.is_null() {
            unsafe { DeleteAppContainerProfile(name.as_ptr()) };
            return Err(Failure::Token);
        }
        Ok(Self { name, sid })
    }

    pub(super) fn local_data(&self) -> Result<PathBuf, Failure> {
        let sid = wide(OsStr::new(&self.sid_string()?))?;
        let mut raw = null_mut();
        let code = unsafe { GetAppContainerFolderPath(sid.as_ptr(), &mut raw) };
        if code < 0 || raw.is_null() {
            if !raw.is_null() {
                unsafe { CoTaskMemFree(raw.cast()) };
            }
            return Err(Failure::ProfileFolder(code));
        }
        let count = (0..32768).find(|&n| unsafe { *raw.add(n) == 0 });
        let path = count.map(|n| {
            PathBuf::from(OsString::from_wide(unsafe {
                std::slice::from_raw_parts(raw, n)
            }))
        });
        unsafe { CoTaskMemFree(raw.cast()) };
        let unique = OsString::from_wide(&self.name[..self.name.len() - 1]);
        path.filter(|p| profile_local_dir(p, &unique))
            .ok_or(Failure::ProfileFolderMismatch)
    }

    pub(crate) fn sid_string(&self) -> Result<String, Failure> {
        let mut p: *mut u16 = null_mut();
        ok(
            unsafe { ConvertSidToStringSidW(self.sid, &mut p) },
            "sid_string",
        )?;
        if p.is_null() {
            return Err(Failure::Token);
        }
        let count = (0..256).find(|&n| unsafe { *p.add(n) == 0 });
        let result = count
            .and_then(|n| String::from_utf16(unsafe { std::slice::from_raw_parts(p, n) }).ok())
            .ok_or(Failure::Token);
        unsafe { LocalFree(p.cast()) };
        result
    }
}

impl Drop for Profile {
    fn drop(&mut self) {
        unsafe {
            FreeSid(self.sid);
            DeleteAppContainerProfile(self.name.as_ptr());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn environment_contains_only_system_and_ephemeral_profile_locations() {
        let profile = Path::new(r"C:\Users\éxample\AppData\Local\Packages\probe.1\AC");
        assert!(profile_local_dir(profile, OsStr::new("Probe.1")));
        assert!(!profile_local_dir(profile, OsStr::new("Probe.2")));
        assert!(!profile_local_dir(
            Path::new(r"C:\Users\éxample\AppData\Local"),
            OsStr::new("Probe.1")
        ));
        assert!(!profile_local_dir(
            Path::new(r"\\host\share\Packages\Probe.1\AC"),
            OsStr::new("Probe.1")
        ));
        let block = environment_block(Path::new(r"C:\Windows"), profile).unwrap();
        assert_eq!(&block[block.len() - 2..], &[0, 0]);
        let pairs = block[..block.len() - 2]
            .split(|c| *c == 0)
            .map(String::from_utf16)
            .collect::<Result<Vec<_>, _>>()
            .unwrap();
        assert_eq!(
            pairs,
            [
                r"LOCALAPPDATA=C:\Users\éxample\AppData\Local\Packages\probe.1\AC",
                r"SystemRoot=C:\Windows",
                r"TEMP=C:\Users\éxample\AppData\Local\Packages\probe.1\AC\Temp",
                r"TMP=C:\Users\éxample\AppData\Local\Packages\probe.1\AC\Temp",
            ]
        );
    }
}
