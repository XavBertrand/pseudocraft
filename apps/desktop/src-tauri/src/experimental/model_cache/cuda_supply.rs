use super::*;

const VERSION_ONNX: &str = "eval-onnx-cuda-win-x64-v1";
const VERSION_QWEN: &str = "eval-qwen-cuda-win-x64-v1";
const WORKER_NAME: &str = "pseudocraft-qwen-cuda-worker.exe";
const MANIFEST: &str = include_str!("../../../../../../tools/m8/cuda-eval-upstream-win-x64.json");

#[derive(Deserialize)]
struct UpstreamManifest<'a> {
    schema: u8,
    #[serde(borrow)]
    archives: Vec<VendorArchive<'a>>,
}

#[derive(Deserialize)]
struct VendorArchive<'a> {
    filename: &'a str,
    url: &'a str,
    bytes: u64,
    sha256: &'a str,
    #[serde(borrow)]
    files: Vec<VendorFile<'a>>,
}

#[derive(Deserialize)]
struct VendorFile<'a> {
    file: &'a str,
    member: &'a str,
    bytes: u64,
    sha256: &'a str,
}

fn sha256_pin(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

fn vendor_archives() -> Result<Vec<VendorArchive<'static>>, Error> {
    let manifest: UpstreamManifest<'static> =
        serde_json::from_str(MANIFEST).map_err(|_| Error::ModelInvalid)?;
    let names = [
        "ort.zip",
        "cuda_cudart.zip",
        "libcublas.zip",
        "libcufft.zip",
        "cudnn.zip",
    ];
    if manifest.schema != 1
        || !manifest.archives.iter().map(|a| a.filename).eq(names)
        || manifest.archives.iter().any(|a| {
            let prefix = match a.filename {
                "ort.zip" => "https://github.com/microsoft/onnxruntime/releases/download/",
                "cudnn.zip" => "https://developer.download.nvidia.com/compute/cudnn/redist/",
                _ => "https://developer.download.nvidia.com/compute/cuda/redist/",
            };
            !a.url.starts_with(prefix)
                || a.bytes == 0
                || !sha256_pin(a.sha256)
                || a.files.is_empty()
                || a.files.iter().any(|f| {
                    !flat_filename(f.file)
                        || f.bytes == 0
                        || !sha256_pin(f.sha256)
                        || f.member.split('/').any(|part| !flat_filename(part))
                })
        })
    {
        return Err(Error::ModelInvalid);
    }
    let mut names = std::collections::BTreeSet::new();
    if manifest
        .archives
        .iter()
        .flat_map(|archive| archive.files.iter())
        .any(|file| !names.insert(file.file.to_ascii_lowercase()))
    {
        return Err(Error::ModelInvalid);
    }
    Ok(manifest.archives)
}

fn worker_spec() -> Result<AcceleratorFile<'static>, Error> {
    let sha256 = option_env!("PSEUDOCRAFT_EVAL_QWEN_CUDA_WORKER_SHA256")
        .filter(|value| sha256_pin(value))
        .ok_or(Error::ModelMissing)?;
    let bytes = option_env!("PSEUDOCRAFT_EVAL_QWEN_CUDA_WORKER_BYTES")
        .and_then(|value| value.parse::<u64>().ok())
        .filter(|&value| value != 0 && value <= 512 * 1024 * 1024)
        .ok_or(Error::ModelMissing)?;
    Ok(AcceleratorFile {
        name: WORKER_NAME,
        bytes,
        sha256,
    })
}

fn worker_slot(worker: &AcceleratorFile<'_>) -> String {
    format!("{VERSION_QWEN}-{}", worker.sha256)
}

fn selected(role: AcceleratorPack, archive: &VendorArchive<'_>) -> bool {
    role == AcceleratorPack::CudaOnnx
        || matches!(archive.filename, "cuda_cudart.zip" | "libcublas.zip")
}

pub(super) fn prepare(
    role: AcceleratorPack,
    active: impl Fn() -> bool,
    mut progress: impl FnMut(u64, u64),
) -> Result<VerifiedAccelerator, Error> {
    let all = vendor_archives()?;
    let worker = (role == AcceleratorPack::CudaQwen)
        .then(worker_spec)
        .transpose()?;
    let plan: Vec<_> = all.iter().filter(|a| selected(role, a)).collect();
    let mut specs: Vec<_> = plan
        .iter()
        .flat_map(|a| &a.files)
        .map(|f| AcceleratorFile {
            name: f.file,
            bytes: f.bytes,
            sha256: f.sha256,
        })
        .collect();
    let slot_name = worker
        .as_ref()
        .map_or_else(|| VERSION_ONNX.to_owned(), worker_slot);
    let worker_path = if let Some(worker) = worker {
        let path = std::env::current_exe()
            .ok()
            .and_then(|exe| {
                exe.parent()
                    .map(|parent| parent.join("assets").join(WORKER_NAME))
            })
            .ok_or(Error::ModelMissing)?;
        specs.push(worker);
        Some(path)
    } else {
        None
    };
    let cache = directory("accelerators")?;
    let _lock = lock(&cache)?;
    let slot = cache.join(slot_name);
    if let Ok(verified) = verified_accelerator_files(&slot, &specs) {
        return Ok(verified);
    }
    if !active() {
        return Err(Error::ModelMissing);
    }
    validate_local(&slot, true).map_err(|_| Error::ModelCache)?;
    if slot.exists() {
        return Err(Error::ModelInvalid);
    }
    let staged = tempfile::tempdir_in(&cache).map_err(|_| Error::ModelCache)?;
    if let Some(worker_path) = worker_path {
        let spec = specs.last().ok_or(Error::ModelInvalid)?;
        validate_local(&worker_path, false).map_err(|_| Error::ModelMissing)?;
        let file = File::open(worker_path).map_err(|_| Error::ModelMissing)?;
        stage_exact(
            &staged.path().join(spec.name),
            file,
            spec.bytes,
            spec.sha256,
        )?;
    }

    // Share already checked CUDA user-mode dependencies across the two
    // isolated DLL directories without trusting an unpinned cache neighbor.
    let peer = cache.join(match role {
        AcceleratorPack::CudaQwen => VERSION_ONNX.to_owned(),
        AcceleratorPack::CudaOnnx => worker_spec().as_ref().map_or(String::new(), worker_slot),
    });
    let total = plan.iter().map(|a| a.bytes).sum();
    let mut completed = 0;
    progress(0, total);
    for archive in plan {
        if !active() {
            return Err(Error::ModelMissing);
        }
        let shared = matches!(archive.filename, "cuda_cudart.zip" | "libcublas.zip");
        let files_match_peer = shared
            && peer != cache
            && archive.files.iter().all(|member| {
                let path = peer.join(member.file);
                fs::metadata(&path).is_ok_and(|m| m.is_file() && m.len() == member.bytes)
                    && needs_repair(&path, member.sha256, member.bytes).is_ok_and(|repair| !repair)
            });
        if files_match_peer {
            for member in &archive.files {
                let source = File::open(peer.join(member.file)).map_err(|_| Error::ModelCache)?;
                stage_exact(
                    &staged.path().join(member.file),
                    source,
                    member.bytes,
                    member.sha256,
                )?;
            }
        } else {
            let response = ureq::AgentBuilder::new()
                .https_only(true)
                .redirects(3)
                .timeout_connect(Duration::from_secs(15))
                .timeout_read(Duration::from_secs(30))
                .build()
                .get(archive.url)
                .set("Accept-Encoding", "identity")
                .call()
                .map_err(|_| Error::ModelDownload)?;
            let temp = NamedTempFile::new_in(&cache).map_err(|_| Error::ModelCache)?;
            let reader = CancelledRead {
                reader: response.into_reader(),
                active: &active,
            };
            let mut reader = reader.take(archive.bytes + 1);
            let mut temp = temp;
            copy_exact(
                &mut reader,
                temp.as_file_mut(),
                archive.bytes,
                archive.sha256,
                |n| {
                    progress(completed + n, total);
                },
            )?;
            temp.rewind().map_err(|_| Error::ModelCache)?;
            unpack(BufReader::new(temp), archive, staged.path())?;
        }
        completed += archive.bytes;
        progress(completed, total);
    }
    drop(verified_accelerator_files(staged.path(), &specs)?);
    if !active() {
        return Err(Error::ModelMissing);
    }
    validate_local(&slot, true).map_err(|_| Error::ModelCache)?;
    // Do not overwrite any previously installed directory in place: the
    // app must never load a mixture of two versions or unchecked neighbors.
    if slot.exists() {
        return Err(Error::ModelInvalid);
    }
    fs::rename(staged.path(), &slot).map_err(|_| Error::ModelCache)?;
    verified_accelerator_files(&slot, &specs)
}

fn unpack(
    source: impl Read + Seek,
    pin: &VendorArchive<'_>,
    directory: &Path,
) -> Result<(), Error> {
    let mut zip = zip::ZipArchive::new(source).map_err(|_| Error::ModelInvalid)?;
    for item in &pin.files {
        let mut entry = zip.by_name(item.member).map_err(|_| Error::ModelInvalid)?;
        if entry.is_dir() || entry.size() != item.bytes {
            return Err(Error::ModelInvalid);
        }
        // Never interpret archived names as destination paths.
        stage_exact(
            &directory.join(item.file),
            &mut entry,
            item.bytes,
            item.sha256,
        )?;
    }
    Ok(())
}

fn stage_exact(path: &Path, mut source: impl Read, len: u64, hash: &str) -> Result<(), Error> {
    let mut target = File::options()
        .create_new(true)
        .write(true)
        .open(path)
        .map_err(|_| Error::ModelCache)?;
    copy_exact(&mut source, &mut target, len, hash, |_| ())?;
    target.sync_all().map_err(|_| Error::ModelCache)
}

fn copy_exact(
    source: &mut impl Read,
    target: &mut impl Write,
    len: u64,
    expected: &str,
    mut progress: impl FnMut(u64),
) -> Result<(), Error> {
    let mut buffer = vec![0; 128 * 1024];
    let mut digest = Sha256::new();
    let mut received = 0;
    loop {
        let n = source.read(&mut buffer).map_err(|_| Error::ModelDownload)?;
        if n == 0 {
            break;
        }
        received += n as u64;
        if received > len {
            return Err(Error::ModelInvalid);
        }
        let data = &buffer[..n];
        target.write_all(data).map_err(|_| Error::ModelCache)?;
        digest.update(data);
        progress(received);
    }
    if received != len || format!("{:x}", digest.finalize()) != expected {
        return Err(Error::ModelInvalid);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;
    use zip::write::SimpleFileOptions;

    #[test]
    fn shas_and_role_archives_are_pinned_to_official_sources() {
        let archives = vendor_archives().unwrap();
        assert_eq!(archives.len(), 5);
        assert!(
            archives
                .iter()
                .all(|a| selected(AcceleratorPack::CudaOnnx, a))
        );
        assert_eq!(
            archives
                .iter()
                .filter(|a| selected(AcceleratorPack::CudaQwen, a))
                .map(|a| a.filename)
                .collect::<Vec<_>>(),
            ["cuda_cudart.zip", "libcublas.zip"]
        );
    }

    #[test]
    fn reject_truncated_oversized_and_tampered_archives_before_extraction() {
        const HASH: &str = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
        for bad in [b"ab".as_slice(), b"abcd", b"abd"] {
            assert!(copy_exact(&mut Cursor::new(bad), &mut Vec::new(), 3, HASH, |_| ()).is_err());
        }
        let mut checked = Vec::new();
        copy_exact(&mut Cursor::new(b"abc"), &mut checked, 3, HASH, |_| ()).unwrap();
        assert_eq!(checked, b"abc");
    }

    #[test]
    fn extract_only_the_authenticated_fixed_member() {
        const HASH: &str = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
        let dir = tempfile::tempdir().unwrap();
        let mut writer = zip::ZipWriter::new(Cursor::new(Vec::new()));
        for name in ["vendor/bin/foo.dll", "unlisted.dll"] {
            writer
                .start_file(name, SimpleFileOptions::default())
                .unwrap();
            writer.write_all(b"abc").unwrap();
        }
        let mut data = writer.finish().unwrap();
        data.set_position(0);
        let pin = VendorArchive {
            filename: "fixture.zip",
            url: "",
            bytes: 0,
            sha256: "",
            files: vec![VendorFile {
                file: "foo.dll",
                member: "vendor/bin/foo.dll",
                bytes: 3,
                sha256: HASH,
            }],
        };
        unpack(data, &pin, dir.path()).unwrap();
        assert_eq!(fs::read(dir.path().join("foo.dll")).unwrap(), b"abc");
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
    }
}
