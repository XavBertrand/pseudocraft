//! A local server, a fake installation and synthetic releases.
use super::{manifest::tests::Signer, transfer::Origin, *};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, HashMap},
    fs,
    io::{BufRead, BufReader, Cursor, Write},
    net::TcpListener,
    sync::{Arc, Mutex},
};
use zip::write::SimpleFileOptions;

#[derive(Clone)]
pub(super) struct Reply {
    pub(super) status: u16,
    pub(super) location: Option<String>,
    pub(super) body: Vec<u8>,
    /// `Content-Length`, when it is not that of the body.
    pub(super) declared: Option<usize>,
}

impl Reply {
    pub(super) fn ok(body: impl Into<Vec<u8>>) -> Self {
        Self {
            status: 200,
            location: None,
            body: body.into(),
            declared: None,
        }
    }

    pub(super) fn redirect(location: &str) -> Self {
        Self {
            status: 302,
            location: Some(location.into()),
            ..Self::ok("")
        }
    }

    /// Announces more than it sends, then closes.
    pub(super) fn truncated(body: impl Into<Vec<u8>>) -> Self {
        let body = body.into();
        Self {
            declared: Some(body.len() + 100),
            ..Self::ok(body)
        }
    }
}

pub(super) struct Server {
    pub(super) base: String,
    replies: Arc<Mutex<HashMap<String, Reply>>>,
    requests: Arc<Mutex<Vec<String>>>,
}

impl Server {
    pub(super) fn start() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let replies = Arc::new(Mutex::new(HashMap::<String, Reply>::new()));
        let requests = Arc::new(Mutex::new(Vec::new()));
        let (routes, seen) = (replies.clone(), requests.clone());
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { continue };
                let mut request = String::new();
                let mut reader = BufReader::new(&stream);
                while reader.read_line(&mut request).is_ok_and(|n| n > 2) {}
                let path = request.split(' ').nth(1).unwrap_or_default().to_owned();
                seen.lock().unwrap().push(request);
                let reply = routes.lock().unwrap().get(&path).cloned();
                let reply = reply.unwrap_or(Reply {
                    status: 404,
                    ..Reply::ok("")
                });
                let mut head = format!(
                    "HTTP/1.1 {} X\r\nConnection: close\r\nContent-Length: {}\r\n",
                    reply.status,
                    reply.declared.unwrap_or(reply.body.len()),
                );
                if let Some(location) = reply.location {
                    head += &format!("Location: {location}\r\n");
                }
                // The client may stop reading: that is what some tests do.
                let _ = stream
                    .write_all(format!("{head}\r\n").as_bytes())
                    .and_then(|()| stream.write_all(&reply.body));
            }
        });
        Self {
            base,
            replies,
            requests,
        }
    }

    pub(super) fn origin(&self) -> Origin {
        Origin::test(&self.base, false)
    }

    pub(super) fn set(&self, path: &str, reply: Reply) {
        self.replies.lock().unwrap().insert(path.into(), reply);
    }

    pub(super) fn requests(&self) -> Vec<String> {
        self.requests.lock().unwrap().clone()
    }
}

pub(super) const LIST: &str = "/repos/XavBertrand/pseudocraft/releases?per_page=100";

pub(super) fn path(version: &str, name: &str) -> String {
    format!("/XavBertrand/pseudocraft/releases/download/v{version}/{name}")
}

pub(super) fn version(text: &str) -> manifest::Version {
    manifest::Version::parse(text).unwrap()
}

pub(super) fn hash(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

pub(super) fn assets(version: &str) -> [String; 3] {
    [
        format!("PseudoCraft-{version}-Windows-x64.zip"),
        format!("PseudoCraft-{version}-update.json"),
        format!("PseudoCraft-{version}-update.json.sig"),
    ]
}

/// One entry of the release list, as GitHub writes it.
pub(super) fn entry(tag: &str, draft: bool, prerelease: bool) -> serde_json::Value {
    let names = assets(tag.strip_prefix('v').unwrap_or(tag));
    serde_json::json!({
        "tag_name": tag,
        "draft": draft,
        "prerelease": prerelease,
        "body": "text which is never shown",
        "assets": names.map(|name| serde_json::json!({
            "name": name,
            "browser_download_url": "http://elsewhere.invalid/file",
        })),
    })
}

pub(super) fn list(server: &Server, entries: &[serde_json::Value]) {
    server.set(LIST, Reply::ok(serde_json::to_vec(entries).unwrap()));
}

pub(super) fn description(version: &str, zip: &[u8]) -> String {
    format!(
        r#"{{"schema":1,"product":"PseudoCraft","version":"{version}","file":"PseudoCraft-{version}-Windows-x64.zip","size":{},"sha256":"{}"}}"#,
        zip.len(),
        hash(zip)
    )
}

/// The three files of a release.
pub(super) fn publish(server: &Server, signer: &Signer, version: &str, zip: &[u8]) {
    let [archive, json, signature] = assets(version);
    let text = description(version, zip);
    server.set(&path(version, &archive), Reply::ok(zip));
    server.set(
        &path(version, &signature),
        Reply::ok(signer.sign(text.as_bytes())),
    );
    server.set(&path(version, &json), Reply::ok(text));
}

/// Names ending in `/` or `\` are written as folder entries.
pub(super) fn zip_of(entries: &[(&str, &str)]) -> Vec<u8> {
    let mut writer = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let options = SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    for (name, content) in entries {
        writer.start_file(*name, options).unwrap();
        writer.write_all(content.as_bytes()).unwrap();
    }
    writer.finish().unwrap().into_inner()
}

pub(super) const GOOD: [(&str, &str); 7] = [
    ("_application/licenses/pdfium/", ""),
    ("PseudoCraft.exe", "new launcher"),
    ("LISEZ-MOI.txt", "read me"),
    ("VERSION.txt", "commit"),
    (
        "_application/PseudoCraft-TXT-EXPERIMENTAL.exe",
        "new application",
    ),
    ("_application/PseudoCraft-Prerequisites.exe", "new checker"),
    ("_application/licenses/pdfium/LICENSE", "licence"),
];

/// Every file and folder under `root`, except the work folder.
pub(super) fn snapshot(root: &Path) -> BTreeMap<PathBuf, Option<Vec<u8>>> {
    let mut found = BTreeMap::new();
    let mut folders = vec![root.to_path_buf()];
    while let Some(folder) = folders.pop() {
        for entry in fs::read_dir(folder).unwrap() {
            let path = entry.unwrap().path();
            if path == root.join("_mise-a-jour") {
                continue;
            }
            let content = if path.is_dir() {
                folders.push(path.clone());
                None
            } else {
                Some(fs::read(&path).unwrap())
            };
            found.insert(path, content);
        }
    }
    found
}

pub(super) struct Installed {
    pub(super) folder: tempfile::TempDir,
    pub(super) root: PathBuf,
    before: BTreeMap<PathBuf, Option<Vec<u8>>>,
}

impl Installed {
    pub(super) fn new() -> Self {
        let folder = tempfile::tempdir().unwrap();
        let root = folder.path().join("portable");
        fs::create_dir_all(root.join("_application/lib")).unwrap();
        for (name, content) in [
            ("PseudoCraft.exe", "old launcher"),
            (
                "_application/PseudoCraft-TXT-EXPERIMENTAL.exe",
                "old application",
            ),
            ("_application/lib/a.dll", "old library"),
        ] {
            fs::write(root.join(name), content).unwrap();
        }
        let before = snapshot(&root);
        Self {
            folder,
            root,
            before,
        }
    }

    pub(super) fn installation(&self) -> Installation {
        Installation::of(
            &self
                .root
                .join("_application/PseudoCraft-TXT-EXPERIMENTAL.exe"),
        )
        .unwrap()
    }

    pub(super) fn work(&self, name: &str) -> PathBuf {
        self.root.join("_mise-a-jour").join(name)
    }

    /// The application and root files are as before.
    #[track_caller]
    pub(super) fn assert_application_untouched(&self) {
        assert_eq!(snapshot(&self.root), self.before);
    }

    /// Also: nothing is ready, and nothing half-made remains.
    #[track_caller]
    pub(super) fn assert_untouched(&self) {
        self.assert_application_untouched();
        for name in ["pret", "nouveau", "racine", "telechargement.zip"] {
            assert!(!self.work(name).exists(), "{name} remains");
        }
    }
}
