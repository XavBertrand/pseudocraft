//! Unpacks a portable ZIP into new folders. Every name is checked before
//! anything is written.
use super::{APPLICATION, Error, LAUNCHER};
use std::{
    collections::HashMap,
    fs::{self, File},
    io::{BufReader, Read, Seek, Write},
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
};
use zip::ZipArchive;

pub(super) const ROOT_FILES: [&str; 3] = [LAUNCHER, "LISEZ-MOI.txt", "VERSION.txt"];
const REQUIRED: [&str; 3] = [
    LAUNCHER,
    "_application/PseudoCraft-TXT-EXPERIMENTAL.exe",
    "_application/PseudoCraft-Prerequisites.exe",
];

#[derive(Clone, Copy)]
pub(super) struct Limits {
    pub(super) entries: usize,
    /// Bytes actually written, whatever the ZIP declares.
    pub(super) bytes: u64,
    /// Fails like a full disk after this many bytes.
    #[cfg(test)]
    pub(super) disk: u64,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            entries: 5000,
            bytes: 500 * 1024 * 1024,
            #[cfg(test)]
            disk: u64::MAX,
        }
    }
}

struct Entry {
    index: usize,
    /// Relative to the ZIP, with `/`.
    name: String,
    folder: bool,
}

pub(super) fn extract(
    mut source: File,
    application: &Path,
    root: &Path,
    limits: Limits,
    cancel: &AtomicBool,
) -> Result<(), Error> {
    source.rewind()?;
    let mut zip = ZipArchive::new(BufReader::new(source)).map_err(|_| Error::Archive)?;
    let entries = inspect(&mut zip, limits)?;
    fs::create_dir(application)?;
    fs::create_dir(root)?;
    let mut written = 0;
    let mut buffer = vec![0; 128 * 1024];
    for entry in entries {
        if cancel.load(Ordering::Relaxed) {
            return Err(Error::Cancelled);
        }
        let target = match entry.name.split_once('/') {
            None if entry.folder => application.to_path_buf(),
            None => root.join(&entry.name),
            Some((_, inside)) => application.join(PathBuf::from_iter(inside.split('/'))),
        };
        if entry.folder {
            fs::create_dir_all(target)?;
            continue;
        }
        fs::create_dir_all(target.parent().ok_or(Error::Archive)?)?;
        let mut content = zip.by_index(entry.index).map_err(|_| Error::Archive)?;
        let mut file = File::options().write(true).create_new(true).open(target)?;
        loop {
            if cancel.load(Ordering::Relaxed) {
                return Err(Error::Cancelled);
            }
            // A damaged entry fails here, its checksum included.
            let read = content.read(&mut buffer).map_err(|_| Error::Archive)?;
            if read == 0 {
                break;
            }
            written += read as u64;
            if written > limits.bytes {
                return Err(Error::Archive);
            }
            #[cfg(test)]
            if written > limits.disk {
                return Err(std::io::Error::from(std::io::ErrorKind::StorageFull).into());
            }
            file.write_all(&buffer[..read])?;
        }
        file.sync_all()?;
    }
    Ok(())
}

fn inspect(zip: &mut ZipArchive<BufReader<File>>, limits: Limits) -> Result<Vec<Entry>, Error> {
    if zip.len() > limits.entries {
        return Err(Error::Archive);
    }
    // Names as Windows compares them, with their spelling and whether a file.
    let mut seen: HashMap<String, (String, bool)> = HashMap::new();
    let mut entries = Vec::with_capacity(zip.len());
    for index in 0..zip.len() {
        let content = zip.by_index_raw(index).map_err(|_| Error::Archive)?;
        if content.is_symlink() {
            return Err(Error::Archive);
        }
        // Compress-Archive may write `\`.
        let name = content.name().replace('\\', "/");
        let folder = name.ends_with('/');
        let name = name.strip_suffix('/').unwrap_or(&name).to_owned();
        if !name.split('/').all(plain_component) {
            return Err(Error::Archive);
        }
        let allowed = match name.split_once('/') {
            Some((first, _)) => first == APPLICATION,
            None if folder => name == APPLICATION,
            None => ROOT_FILES.contains(&name.as_str()),
        };
        if !allowed {
            return Err(Error::Archive);
        }
        // Its folders may be listed before it, after it or not at all.
        for (at, _) in name.match_indices('/') {
            let parent = &name[..at];
            match seen.get(&parent.to_uppercase()) {
                Some((spelling, file)) if *file || spelling != parent => {
                    return Err(Error::Archive);
                }
                Some(_) => {}
                None => {
                    seen.insert(parent.to_uppercase(), (parent.to_owned(), false));
                }
            }
        }
        match seen.insert(name.to_uppercase(), (name.clone(), !folder)) {
            // A folder already implied by what it holds.
            Some((spelling, false)) if folder && spelling == name => {}
            Some(_) => return Err(Error::Archive),
            None => {}
        }
        entries.push(Entry {
            index,
            name,
            folder,
        });
    }
    if !REQUIRED.iter().all(|required| {
        entries
            .iter()
            .any(|entry| !entry.folder && entry.name == *required)
    }) {
        return Err(Error::Archive);
    }
    Ok(entries)
}

/// One part of a path which Windows takes literally.
fn plain_component(part: &str) -> bool {
    let stem = part.split('.').next().unwrap_or_default().trim_end();
    let stem = stem.to_ascii_uppercase();
    let device = matches!(
        stem.as_str(),
        "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
    ) || stem
        .strip_prefix("COM")
        .or_else(|| stem.strip_prefix("LPT"))
        .is_some_and(|number| {
            matches!(
                number,
                "0" | "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³"
            )
        });
    !part.is_empty()
        && !part.ends_with([' ', '.'])
        && !part.contains(|c: char| c.is_control() || r#":*?"<>|"#.contains(c))
        && !device
}
