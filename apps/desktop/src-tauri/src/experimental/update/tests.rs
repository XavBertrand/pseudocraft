use super::{
    archive::Limits,
    manifest::{Manifest, Version, tests::Signer},
    release::search,
    staging::prepare,
    test_support::*,
    transfer::Origin,
    *,
};
use std::{
    fs,
    sync::atomic::{AtomicBool, Ordering},
};

fn find(installed: &Installed, server: &Server, signer: &Signer) -> Result<Option<Version>, Error> {
    let found = search(
        &installed.installation(),
        &server.origin(),
        Some(&signer.public()),
        version("1.0.0"),
    );
    // Searching never writes.
    installed.assert_untouched();
    assert!(!installed.root.join("_mise-a-jour").exists());
    found.map(|manifest| manifest.map(|manifest| manifest.version))
}

fn manifest_of(zip: &[u8]) -> Manifest {
    Manifest {
        version: version("1.1.0"),
        file: "PseudoCraft-1.1.0-Windows-x64.zip".into(),
        size: zip.len() as u64,
        sha256: hash(zip),
    }
}

const ZIP_PATH: &str =
    "/XavBertrand/pseudocraft/releases/download/v1.1.0/PseudoCraft-1.1.0-Windows-x64.zip";

/// Stages the ZIP described by `manifest`, the server answering `reply`.
fn stage_with(
    installed: &Installed,
    manifest: &Manifest,
    reply: Reply,
    limits: Limits,
) -> Result<(), Error> {
    let server = Server::start();
    server.set(ZIP_PATH, reply);
    prepare(
        &installed.installation(),
        &server.origin(),
        manifest,
        limits,
        &AtomicBool::new(false),
        &mut |_, _| {},
    )
}

fn stage(installed: &Installed, zip: &[u8]) -> Result<(), Error> {
    stage_with(
        installed,
        &manifest_of(zip),
        Reply::ok(zip),
        Limits::default(),
    )
}

#[track_caller]
fn assert_ready(installed: &Installed) {
    installed.assert_application_untouched();
    assert_eq!(fs::read_to_string(installed.work("pret")).unwrap(), "1.1.0");
    for (name, content) in [
        ("racine/PseudoCraft.exe", "new launcher"),
        ("racine/LISEZ-MOI.txt", "read me"),
        ("racine/VERSION.txt", "commit"),
        (
            "nouveau/PseudoCraft-TXT-EXPERIMENTAL.exe",
            "new application",
        ),
        ("nouveau/PseudoCraft-Prerequisites.exe", "new checker"),
        ("nouveau/licenses/pdfium/LICENSE", "licence"),
    ] {
        assert_eq!(fs::read_to_string(installed.work(name)).unwrap(), content);
    }
    assert!(!installed.work("telechargement.zip").exists());
}

#[test]
fn only_a_portable_layout_can_be_updated() {
    let installed = Installed::new();
    let root = &installed.root;
    assert!(Installation::of(&root.join("_application/x.exe")).is_some());
    assert!(Installation::of(&root.join("_APPLICATION/x.exe")).is_some());
    assert!(Installation::of(&root.join("x.exe")).is_none());
    assert!(Installation::of(&root.join("target/x.exe")).is_none());
    fs::remove_file(root.join("PseudoCraft.exe")).unwrap();
    assert!(Installation::of(&root.join("_application/x.exe")).is_none());
}

#[cfg(not(feature = "update-trial"))]
#[test]
fn without_the_trial_feature_only_github_over_https_is_asked() {
    let origin = Origin::built_in();
    assert!(origin.https_only());
    assert_eq!(
        origin.releases(),
        "https://api.github.com/repos/XavBertrand/pseudocraft/releases?per_page=100"
    );
    assert_eq!(
        origin.asset("1.2.3", "file"),
        "https://github.com/XavBertrand/pseudocraft/releases/download/v1.2.3/file"
    );
    // The flag which refuses `http`, tried below on a test server.
    let server = Server::start();
    assert_eq!(
        Origin::test(&server.base, true).small(&format!("{}/x", server.base), 10),
        Err(Error::Network)
    );
    assert!(server.requests().is_empty());
}

#[cfg(feature = "update-trial")]
#[test]
fn the_trial_build_asks_this_machine_and_trusts_its_own_key() {
    let origin = Origin::built_in();
    assert!(!origin.https_only());
    let releases = origin.releases();
    let base = releases.split("/repos/").next().unwrap();
    assert!(super::transfer::is_loopback(base));
    assert!(super::manifest::PublicKey::embedded().is_some());
}

#[test]
fn a_trial_origin_is_this_machine_and_a_port() {
    use super::transfer::is_loopback;
    for origin in ["http://127.0.0.1:1", "http://127.0.0.1:65535"] {
        assert!(is_loopback(origin), "{origin}");
    }
    for origin in [
        "",
        "http://127.0.0.1",
        "http://127.0.0.1:",
        "http://127.0.0.1:0",
        "http://127.0.0.1:080",
        "http://127.0.0.1:65536",
        "http://127.0.0.1:123456",
        "http://127.0.0.1:80/",
        "http://127.0.0.1:80@example.invalid",
        "http://127.0.0.10:80",
        "http://localhost:80",
        "https://127.0.0.1:80",
    ] {
        assert!(!is_loopback(origin), "{origin}");
    }
}

#[test]
fn the_newest_official_release_is_offered_whatever_else_the_list_holds() {
    let (installed, server, signer) = (Installed::new(), Server::start(), Signer::new());
    let mut incomplete = entry("v3.0.0", false, false);
    incomplete["assets"].as_array_mut().unwrap().pop();
    let mut odd_asset = entry("v1.2.0", false, false);
    odd_asset["assets"]
        .as_array_mut()
        .unwrap()
        .insert(0, serde_json::json!(7));
    list(
        &server,
        &[
            serde_json::json!("not a release"),
            serde_json::json!({"tag_name": 4}),
            entry("model-c11-1", false, false),
            entry("v9.0.0", true, false),
            entry("v8.0.0", false, true),
            entry("v07.0.0", false, false),
            entry("6.0.0", false, false),
            entry("v5.0.0-rc1", false, false),
            incomplete,
            entry("v1.1.0", false, false),
            odd_asset,
            entry("v0.9.0", false, false),
        ],
    );
    publish(&server, &signer, "1.2.0", b"zip");
    assert_eq!(
        find(&installed, &server, &signer),
        Ok(Some(version("1.2.0")))
    );

    // Nothing about this machine or this version is sent.
    let requests = server.requests();
    assert_eq!(requests.len(), 3);
    for request in requests {
        let request = request.to_ascii_lowercase();
        assert!(request.contains("user-agent: pseudocraft\r\n"), "{request}");
        for absent in ["authorization", "cookie", "1.0.0", "pseudocraft/0"] {
            assert!(!request.contains(absent), "{request}");
        }
    }
}

#[test]
fn nothing_newer_means_no_request_for_any_file() {
    let (installed, server, signer) = (Installed::new(), Server::start(), Signer::new());
    for entries in [
        vec![],
        vec![entry("v1.0.0", false, false), entry("v0.9.0", false, false)],
    ] {
        list(&server, &entries);
        assert_eq!(find(&installed, &server, &signer), Ok(None));
    }
    assert_eq!(server.requests().len(), 2);
}

#[test]
fn a_bad_signature_on_the_newest_offers_nothing_older() {
    let (installed, server, signer) = (Installed::new(), Server::start(), Signer::new());
    list(
        &server,
        &[entry("v1.1.0", false, false), entry("v1.2.0", false, false)],
    );
    publish(&server, &signer, "1.1.0", b"zip");
    publish(&server, &Signer::new(), "1.2.0", b"zip");
    assert_eq!(find(&installed, &server, &signer), Ok(None));
    assert!(server.requests().iter().all(|r| !r.contains("v1.1.0")));
}

#[test]
fn a_signed_description_of_another_or_older_version_is_not_offered() {
    let (installed, server, signer) = (Installed::new(), Server::start(), Signer::new());
    list(&server, &[entry("v1.2.0", false, false)]);
    let [_, json, signature] = assets("1.2.0");
    // Newer than this build but not that of the release, then older.
    for other in ["1.3.0", "0.9.0", "1.0.0"] {
        let text = description(other, b"zip");
        server.set(
            &path("1.2.0", &signature),
            Reply::ok(signer.sign(text.as_bytes())),
        );
        server.set(&path("1.2.0", &json), Reply::ok(text));
        assert_eq!(find(&installed, &server, &signer), Ok(None), "{other}");
    }
}

#[test]
fn a_network_failure_or_a_strange_response_offers_nothing() {
    let (installed, signer) = (Installed::new(), Signer::new());

    // Offline: nothing listens on this port any more.
    let port = std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let found = search(
        &installed.installation(),
        &Origin::test(&format!("http://127.0.0.1:{port}"), false),
        Some(&signer.public()),
        version("1.0.0"),
    );
    assert_eq!(found, Err(Error::Network));
    installed.assert_untouched();

    let server = Server::start();
    assert_eq!(find(&installed, &server, &signer), Err(Error::Network));
    for (reply, expected) in [
        (Reply::truncated("[]"), Error::Network),
        (Reply::ok("[{\"tag_name\":"), Error::Response),
        (Reply::ok("{\"message\":\"rate limit\"}"), Error::Response),
        (Reply::ok(" ".repeat(2 * 1024 * 1024 + 1)), Error::Response),
    ] {
        server.set(LIST, reply);
        assert_eq!(find(&installed, &server, &signer), Err(expected));
    }

    list(&server, &[entry("v1.2.0", false, false)]);
    assert_eq!(find(&installed, &server, &signer), Err(Error::Network));
    publish(&server, &signer, "1.2.0", b"zip");
    let [_, json, signature] = assets("1.2.0");
    for name in [&json, &signature] {
        publish(&server, &signer, "1.2.0", b"zip");
        server.set(&path("1.2.0", name), Reply::ok(vec![b' '; 4097]));
        assert_eq!(find(&installed, &server, &signer), Ok(None));
        server.set(&path("1.2.0", name), Reply::truncated("{"));
        assert_eq!(find(&installed, &server, &signer), Err(Error::Network));
    }
}

#[test]
fn without_a_public_key_nothing_is_asked() {
    let (installed, server) = (Installed::new(), Server::start());
    let found = search(
        &installed.installation(),
        &server.origin(),
        None,
        version("1.0.0"),
    );
    assert_eq!(found, Err(Error::Unavailable));
    assert!(server.requests().is_empty());
}

#[test]
fn redirects_are_followed_a_few_times_only() {
    let server = Server::start();
    let url = format!("{}/start", server.base);
    server.set("/start", Reply::redirect("/end"));
    server.set("/end", Reply::ok("found"));
    assert_eq!(server.origin().small(&url, 10), Ok(b"found".to_vec()));
    server.set("/end", Reply::redirect("/start"));
    assert_eq!(server.origin().small(&url, 10), Err(Error::Network));
    assert!(server.requests().len() <= 2 + 5);
}

#[test]
fn a_release_is_searched_downloaded_and_made_ready() {
    let (installed, server, signer) = (Installed::new(), Server::start(), Signer::new());
    let zip = zip_of(&GOOD);
    list(&server, &[entry("v1.1.0", false, false)]);
    publish(&server, &signer, "1.1.0", &zip);
    // GitHub redirects downloads to another address.
    server.set(ZIP_PATH, Reply::redirect("/storage"));
    server.set("/storage", Reply::ok(zip.clone()));
    let manifest = search(
        &installed.installation(),
        &server.origin(),
        Some(&signer.public()),
        version("1.0.0"),
    )
    .unwrap()
    .unwrap();
    let mut progress = Vec::new();
    prepare(
        &installed.installation(),
        &server.origin(),
        &manifest,
        Limits::default(),
        &AtomicBool::new(false),
        &mut |received, total| progress.push((received, total)),
    )
    .unwrap();
    assert_ready(&installed);
    let size = zip.len() as u64;
    assert_eq!(progress.first(), Some(&(0, size)));
    assert_eq!(progress.last(), Some(&(size, size)));
}

#[test]
fn backslash_names_and_folders_listed_late_are_accepted() {
    let installed = Installed::new();
    let mut entries: Vec<(String, &str)> = GOOD
        .iter()
        .map(|(name, content)| (name.replace('/', "\\"), *content))
        .collect();
    // The folder after what it holds, and the application folder itself.
    entries.rotate_left(1);
    entries.push(("_application\\".into(), ""));
    let entries: Vec<_> = entries
        .iter()
        .map(|(name, content)| (name.as_str(), *content))
        .collect();
    let zip = zip_of(&entries);
    assert!(zip.windows(13).any(|bytes| bytes == b"_application\\"));
    stage(&installed, &zip).unwrap();
    assert_ready(&installed);
    assert!(installed.work("nouveau/licenses/pdfium").is_dir());
}

#[cfg(windows)]
#[test]
fn a_zip_from_compress_archive_is_accepted() {
    let installed = Installed::new();
    let layout = installed.folder.path().join("layout");
    for (name, content) in GOOD {
        let file = layout.join(name);
        if name.ends_with('/') {
            fs::create_dir_all(file).unwrap();
        } else {
            fs::create_dir_all(file.parent().unwrap()).unwrap();
            fs::write(file, content).unwrap();
        }
    }
    fs::create_dir(layout.join("_application/licenses/empty")).unwrap();
    // As tools/m3b/pack-windows-portable.ps1 does.
    let status = std::process::Command::new("pwsh")
        .args(["-NoProfile", "-NonInteractive", "-Command"])
        .arg("Compress-Archive -Path (Join-Path $env:LAYOUT '*') -DestinationPath $env:PACKED")
        .env("LAYOUT", &layout)
        .env("PACKED", installed.folder.path().join("release.zip"))
        .status()
        .expect("PowerShell 7, which the build also needs");
    assert!(status.success());
    let zip = fs::read(installed.folder.path().join("release.zip")).unwrap();
    stage(&installed, &zip).unwrap();
    assert_ready(&installed);
    assert!(installed.work("nouveau/licenses/empty").is_dir());
}

#[test]
fn a_download_which_is_not_what_was_signed_leaves_nothing_ready() {
    let installed = Installed::new();
    let zip = zip_of(&GOOD);
    let manifest = manifest_of(&zip);
    let mut altered = zip.clone();
    altered[zip.len() / 2] ^= 1;
    let mut longer = zip.clone();
    longer.push(0);
    let huge = vec![0; zip.len() + 5_000_000];
    for (reply, expected) in [
        (Reply::ok(altered), Error::Integrity),
        (Reply::ok(longer), Error::Integrity),
        (Reply::ok(huge), Error::Integrity),
        (Reply::ok(&zip[..zip.len() - 1]), Error::Integrity),
        (Reply::truncated(&zip[..10]), Error::Network),
        (
            Reply {
                status: 500,
                ..Reply::ok("")
            },
            Error::Network,
        ),
    ] {
        assert_eq!(
            stage_with(&installed, &manifest, reply, Limits::default()),
            Err(expected)
        );
        installed.assert_untouched();
    }
}

#[test]
fn the_transfer_stops_at_the_first_excess_byte() {
    let server = Server::start();
    server.set("/x", Reply::ok(vec![1; 1_000_000]));
    let mut written = Vec::new();
    assert_eq!(
        server.origin().large(
            &format!("{}/x", server.base),
            10,
            "",
            &mut written,
            &AtomicBool::new(false),
            &mut |_, _| {},
        ),
        Err(Error::Integrity)
    );
    assert!(written.len() <= 10);
}

#[test]
fn a_disk_filling_up_during_the_download_is_reported() {
    struct Full;
    impl std::io::Write for Full {
        fn write(&mut self, _: &[u8]) -> std::io::Result<usize> {
            Err(std::io::ErrorKind::StorageFull.into())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    let server = Server::start();
    server.set("/x", Reply::ok("zip"));
    assert_eq!(
        server.origin().large(
            &format!("{}/x", server.base),
            3,
            &hash(b"zip"),
            &mut Full,
            &AtomicBool::new(false),
            &mut |_, _| {},
        ),
        Err(Error::DiskFull)
    );
}

#[test]
fn a_dangerous_or_incomplete_zip_leaves_nothing_ready() {
    let installed = Installed::new();
    for name in [
        "../evil",
        "_application/../../evil",
        "_application\\..\\..\\evil",
        "/evil",
        "\\\\server\\share\\evil",
        "C:/evil",
        "_application/C:evil",
        "_application/file:stream",
        "_application/CON",
        "_application/nul.txt",
        "_application/Com1.log",
        "_application/trailing.",
        "_application/trailing ",
        "_application//empty",
        "_application/./dot",
        "_application/star*",
        "evil.exe",
        "other/file",
        "other/",
        "_Application/file",
        "pseudocraft.exe",
        "_application",
        // Duplicates without case, and a file used as a folder.
        "_application/PSEUDOCRAFT-PREREQUISITES.EXE",
        "_application/Licenses/other",
        "_application\\PseudoCraft-Prerequisites.exe",
        "_application/PseudoCraft-Prerequisites.exe/inside",
        "_application/licenses/pdfium",
    ] {
        let mut entries = GOOD.to_vec();
        entries.push((name, "evil"));
        assert_eq!(
            stage(&installed, &zip_of(&entries)),
            Err(Error::Archive),
            "{name}"
        );
        installed.assert_untouched();
    }
    assert!(!installed.folder.path().join("evil").exists());

    for missing in [
        "PseudoCraft.exe",
        "_application/PseudoCraft-TXT-EXPERIMENTAL.exe",
        "_application/PseudoCraft-Prerequisites.exe",
    ] {
        let mut entries = GOOD.to_vec();
        entries.retain(|(name, _)| *name != missing);
        assert_eq!(stage(&installed, &zip_of(&entries)), Err(Error::Archive));
        installed.assert_untouched();
    }

    let mut link = zip::ZipWriter::new_append(std::io::Cursor::new(zip_of(&GOOD))).unwrap();
    link.add_symlink(
        "_application/link",
        "../..",
        zip::write::SimpleFileOptions::default(),
    )
    .unwrap();
    let link = link.finish().unwrap().into_inner();
    assert_eq!(stage(&installed, &link), Err(Error::Archive));
    installed.assert_untouched();

    // The digest of a ZIP whose content no longer matches its checksum.
    let mut damaged = zip_of(&GOOD);
    let at = damaged
        .windows(15)
        .position(|bytes| bytes == b"new application")
        .unwrap();
    damaged[at] = b'N';
    assert_eq!(stage(&installed, &damaged), Err(Error::Archive));
    installed.assert_untouched();
    assert_eq!(stage(&installed, b"not a zip"), Err(Error::Archive));
    installed.assert_untouched();
}

#[test]
fn extraction_is_bounded_in_entries_and_bytes_and_survives_a_full_disk() {
    let installed = Installed::new();
    let zip = zip_of(&GOOD);
    let bytes: u64 = GOOD.iter().map(|(_, content)| content.len() as u64).sum();
    let limits = Limits::default();
    let bounded = |limits| {
        stage_with(
            &installed,
            &manifest_of(&zip),
            Reply::ok(zip.clone()),
            limits,
        )
    };
    for (limits, expected) in [
        (
            Limits {
                entries: GOOD.len() - 1,
                ..limits
            },
            Error::Archive,
        ),
        (
            Limits {
                bytes: bytes - 1,
                ..limits
            },
            Error::Archive,
        ),
        (
            Limits {
                disk: bytes / 2,
                ..limits
            },
            Error::DiskFull,
        ),
    ] {
        assert_eq!(bounded(limits), Err(expected));
        installed.assert_untouched();
    }
    bounded(Limits {
        entries: GOOD.len(),
        bytes,
        ..limits
    })
    .unwrap();
    assert_ready(&installed);
}

#[test]
fn cancelling_during_download_or_extraction_leaves_nothing_ready() {
    let installed = Installed::new();
    let zip = zip_of(&GOOD);
    let size = zip.len() as u64;
    // At the start of the download, then once it is complete.
    for at in [0, size] {
        let server = Server::start();
        server.set(ZIP_PATH, Reply::ok(zip.clone()));
        let cancel = AtomicBool::new(false);
        let result = prepare(
            &installed.installation(),
            &server.origin(),
            &manifest_of(&zip),
            Limits::default(),
            &cancel,
            &mut |received, _| {
                if received == at {
                    cancel.store(true, Ordering::Relaxed);
                }
            },
        );
        assert_eq!(result, Err(Error::Cancelled));
        installed.assert_untouched();
    }
}

#[test]
fn only_an_older_preparation_is_replaced_never_what_the_launcher_owns() {
    let installed = Installed::new();
    let kept = ["confirme", "refuse", "ancien/file"];
    fs::create_dir_all(installed.work("ancien")).unwrap();
    fs::create_dir_all(installed.work("nouveau/stale")).unwrap();
    for name in kept {
        fs::write(installed.work(name), "kept").unwrap();
    }
    for name in ["pret", "nouveau/stale/file", "telechargement.zip"] {
        fs::write(installed.work(name), "0.0.1").unwrap();
    }
    // A failure removes the older preparation too.
    assert_eq!(stage(&installed, b"not a zip"), Err(Error::Archive));
    installed.assert_untouched();
    stage(&installed, &zip_of(&GOOD)).unwrap();
    assert_ready(&installed);
    assert!(!installed.work("nouveau/stale").exists());
    for name in kept {
        assert_eq!(fs::read_to_string(installed.work(name)).unwrap(), "kept");
    }
}

#[test]
fn a_version_still_on_trial_or_another_preparation_blocks_this_one() {
    let installed = Installed::new();
    let zip = zip_of(&GOOD);
    stage(&installed, &zip).unwrap();

    fs::write(installed.work("essai"), "1.0.0").unwrap();
    assert_eq!(stage(&installed, &zip), Err(Error::TrialPending));
    assert_ready(&installed);
    assert_eq!(
        fs::read_to_string(installed.work("essai")).unwrap(),
        "1.0.0"
    );
    fs::remove_file(installed.work("essai")).unwrap();

    let lock = fs::File::options()
        .write(true)
        .open(installed.work("verrou"))
        .unwrap();
    lock.try_lock().unwrap();
    assert_eq!(stage(&installed, &zip), Err(Error::Busy));
    assert_ready(&installed);
    drop(lock);
    stage(&installed, &zip).unwrap();
}

/// Denies the creation of files in `folder`, until dropped.
struct ReadOnly(PathBuf);

impl ReadOnly {
    fn new(folder: &Path) -> Self {
        Self::set(folder, true);
        Self(folder.to_path_buf())
    }

    // The read-only attribute means nothing on a Windows folder.
    #[cfg(windows)]
    fn set(folder: &Path, denied: bool) {
        let mut command = std::process::Command::new("icacls");
        command.arg(folder);
        if denied {
            command.args(["/deny", "*S-1-1-0:(WD,AD)"]);
        } else {
            command.args(["/remove:d", "*S-1-1-0"]);
        }
        assert!(command.output().unwrap().status.success());
    }

    #[cfg(unix)]
    fn set(folder: &Path, denied: bool) {
        use std::os::unix::fs::PermissionsExt;
        let mode = if denied { 0o500 } else { 0o700 };
        fs::set_permissions(folder, fs::Permissions::from_mode(mode)).unwrap();
    }
}

impl Drop for ReadOnly {
    fn drop(&mut self) {
        Self::set(&self.0, false);
    }
}

#[test]
fn a_read_only_folder_is_refused_before_downloading() {
    // With and without a work folder left by an earlier update.
    for existing in [false, true] {
        let installed = Installed::new();
        if existing {
            fs::create_dir(installed.root.join("_mise-a-jour")).unwrap();
        }
        let server = Server::start();
        let guard = ReadOnly::new(&installed.root);
        let result = prepare(
            &installed.installation(),
            &server.origin(),
            &manifest_of(b"zip"),
            Limits::default(),
            &AtomicBool::new(false),
            &mut |_, _| {},
        );
        drop(guard);
        assert_eq!(result, Err(Error::NotWritable), "{existing}");
        assert!(server.requests().is_empty());
        installed.assert_untouched();
    }
}

#[cfg(windows)]
fn junction(link: &Path, target: &Path) {
    let output = std::process::Command::new("cmd")
        .args(["/C", "mklink", "/J"])
        // `mklink` reads `/` as a switch.
        .arg(link.components().collect::<PathBuf>())
        .arg(target.components().collect::<PathBuf>())
        .output()
        .unwrap();
    assert!(output.status.success());
}

#[cfg(windows)]
#[test]
fn a_junction_is_never_followed() {
    let zip = zip_of(&GOOD);
    // The work folder, then a folder inside what would be removed.
    for at in [
        "_mise-a-jour",
        "_mise-a-jour/nouveau",
        "_mise-a-jour/nouveau/deep/link",
    ] {
        let installed = Installed::new();
        let outside = installed.folder.path().join("outside");
        fs::create_dir(&outside).unwrap();
        for name in ["precious", "pret", "telechargement.zip"] {
            fs::write(outside.join(name), "precious").unwrap();
        }
        let link = installed.root.join(at);
        fs::create_dir_all(link.parent().unwrap()).unwrap();
        junction(&link, &outside);
        assert_eq!(stage(&installed, &zip), Err(Error::UnsafeFolder), "{at}");
        installed.assert_application_untouched();
        assert!(!installed.work("pret").is_file() || at == "_mise-a-jour");
        assert_eq!(fs::read_dir(&outside).unwrap().count(), 3, "{at}");
        assert_eq!(
            fs::read_to_string(outside.join("precious")).unwrap(),
            "precious"
        );
    }

    // The installation itself.
    let installed = Installed::new();
    let link = installed.folder.path().join("linked");
    junction(&link, &installed.root);
    let installation = Installation::of(&link.join("_application/x.exe")).unwrap();
    let server = Server::start();
    let result = prepare(
        &installation,
        &server.origin(),
        &manifest_of(&zip),
        Limits::default(),
        &AtomicBool::new(false),
        &mut |_, _| {},
    );
    assert_eq!(result, Err(Error::UnsafeFolder));
    installed.assert_untouched();
}

/// Set in the process of its own where the proxy variables are tried: setting
/// them here would reach every other test.
const PROXIED: &str = "PSEUDOCRAFT_TEST_PROXIED";

#[test]
fn proxy_variables_carry_published_requests_and_never_those_to_this_machine() {
    let published = "https://release.invalid";
    if std::env::var_os(PROXIED).is_none() {
        let proxy = Server::start();
        let (_, module) = module_path!().split_once("::").unwrap();
        let name = format!(
            "{module}::proxy_variables_carry_published_requests_and_never_those_to_this_machine"
        );
        let output = std::process::Command::new(std::env::current_exe().unwrap())
            .args([&name, "--exact"])
            .env(PROXIED, "1")
            .env("ALL_PROXY", &proxy.base)
            .env("HTTPS_PROXY", &proxy.base)
            .env("HTTP_PROXY", &proxy.base)
            .output()
            .unwrap();
        let said = String::from_utf8_lossy(&output.stdout);
        assert!(output.status.success(), "{said}");
        assert!(said.contains("1 passed"), "{said}");
        // Only the published request went through it.
        let seen = proxy.requests();
        assert_eq!(seen.len(), 1, "{seen:?}");
        assert!(
            seen[0].starts_with("CONNECT release.invalid:443 "),
            "{seen:?}"
        );
        return;
    }
    let server = Server::start();
    server.set("/here", Reply::ok("here"));
    assert_eq!(
        server.origin().small(&format!("{}/here", server.base), 10),
        Ok(b"here".to_vec())
    );
    assert_eq!(
        Origin::test(published, true).small(&format!("{published}/x"), 10),
        Err(Error::Network)
    );
}
