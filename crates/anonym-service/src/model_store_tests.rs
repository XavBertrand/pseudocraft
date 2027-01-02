//! A local server which plays the failures of a real one.
use super::*;
use std::{
    cell::Cell,
    io::{BufRead, BufReader},
    net::{Shutdown, TcpListener},
    sync::{Arc, Mutex},
    thread,
};

/// What the server does with one request.
#[derive(Clone)]
pub(crate) enum Answer {
    /// The file, or the range asked for.
    Serve(Vec<u8>),
    /// The whole file whatever is asked.
    IgnoreRange(Vec<u8>),
    /// Announces the whole file and closes after `usize` bytes of it.
    Cut(Vec<u8>, usize),
    /// A partial answer which is not the range asked for.
    WrongRange(Vec<u8>),
    Redirect(String),
    Refused,
}

pub(crate) struct Server {
    pub(crate) url: String,
    requests: Arc<Mutex<Vec<String>>>,
}

impl Server {
    /// Answers each request with the next answer, then with the last one.
    pub(crate) fn new(answers: Vec<Answer>) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/model.bin", listener.local_addr().unwrap());
        let requests = Arc::new(Mutex::new(Vec::new()));
        let seen = Arc::clone(&requests);
        thread::spawn(move || {
            for (turn, stream) in listener.incoming().enumerate() {
                let mut stream = stream.unwrap();
                let mut head = String::new();
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                loop {
                    let mut line = String::new();
                    if reader.read_line(&mut line).unwrap_or(0) == 0 || line == "\r\n" {
                        break;
                    }
                    head.push_str(&line);
                }
                let from = head
                    .lines()
                    .find_map(|line| line.strip_prefix("Range: bytes="))
                    .and_then(|range| range.trim_end_matches('-').parse::<usize>().ok());
                seen.lock().unwrap().push(head);
                let answer = answers
                    .get(turn)
                    .or(answers.last())
                    .expect("an answer")
                    .clone();
                let (status, headers, body, announced) = match answer {
                    Answer::Serve(all) => match from {
                        Some(from) if from < all.len() => (
                            "206 Partial Content",
                            format!(
                                "Content-Range: bytes {from}-{}/{}\r\n",
                                all.len() - 1,
                                all.len()
                            ),
                            all[from..].to_vec(),
                            all.len() - from,
                        ),
                        _ => ("200 OK", String::new(), all.clone(), all.len()),
                    },
                    Answer::IgnoreRange(all) => ("200 OK", String::new(), all.clone(), all.len()),
                    Answer::Cut(all, at) => {
                        ("200 OK", String::new(), all[..at].to_vec(), all.len())
                    }
                    Answer::WrongRange(all) => match from {
                        Some(_) => (
                            "206 Partial Content",
                            format!("Content-Range: bytes 0-{}/{}\r\n", all.len() - 1, all.len()),
                            all.clone(),
                            all.len(),
                        ),
                        None => ("200 OK", String::new(), all.clone(), all.len()),
                    },
                    Answer::Redirect(to) => {
                        ("302 Found", format!("Location: {to}\r\n"), Vec::new(), 0)
                    }
                    Answer::Refused => ("403 Forbidden", String::new(), Vec::new(), 0),
                };
                // Closing while the answer is still on its way resets the
                // connection on Windows, and the client loses the end of it:
                // the server closes after the client. Each answer waits on its
                // own, as a client may ask again before it closes.
                thread::spawn(move || {
                    let _ = write!(
                        stream,
                        "HTTP/1.1 {status}\r\n{headers}Content-Length: {announced}\r\nConnection: close\r\n\r\n"
                    );
                    let _ = stream.write_all(&body);
                    let _ = stream.shutdown(Shutdown::Write);
                    let _ = io::copy(&mut stream, &mut io::sink());
                });
            }
        });
        Self { url, requests }
    }

    pub(crate) fn requests(&self) -> Vec<String> {
        self.requests.lock().unwrap().clone()
    }
}

pub(crate) const LOCAL: Origin = Origin {
    https_only: false,
    host: |host| host == "127.0.0.1",
};

fn content() -> Vec<u8> {
    (0..500_000u32).map(|n| (n % 251) as u8).collect()
}

fn hash(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

fn install<'a>(dir: &'a Path) -> Install<'a> {
    Install {
        dir,
        lock: ".lock",
        previous: None,
        origin: LOCAL,
    }
}

fn run(dir: &Path, url: &str, bytes: &[u8]) -> Result<(), Error> {
    let sha256 = hash(bytes);
    let asset = Asset {
        name: "model.bin",
        bytes: bytes.len() as u64,
        sha256: &sha256,
        url,
    };
    install(dir).run(&[asset], || true, |_, _| {})
}

#[test]
fn a_cut_transfer_resumes_from_what_it_holds() {
    let all = content();
    let dir = tempfile::tempdir().unwrap();
    let server = Server::new(vec![
        Answer::Cut(all.clone(), 200_000),
        Answer::Serve(all.clone()),
    ]);
    assert_eq!(run(dir.path(), &server.url, &all), Err(Error::Network));
    assert!(!dir.path().join("model.bin").exists());
    run(dir.path(), &server.url, &all).unwrap();
    assert_eq!(fs::read(dir.path().join("model.bin")).unwrap(), all);
    let requests = server.requests();
    assert!(requests[1].contains("Range: bytes=200000-"), "{requests:?}");
    assert!(!requests.iter().any(|head| head.contains("Authorization")));
}

#[test]
fn a_server_which_does_not_give_the_range_starts_over() {
    let all = content();
    for second in [
        Answer::IgnoreRange(all.clone()),
        Answer::WrongRange(all.clone()),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let server = Server::new(vec![Answer::Cut(all.clone(), 100), second, {
            Answer::Serve(all.clone())
        }]);
        assert_eq!(run(dir.path(), &server.url, &all), Err(Error::Network));
        run(dir.path(), &server.url, &all).unwrap();
        assert_eq!(fs::read(dir.path().join("model.bin")).unwrap(), all);
    }
}

#[test]
fn a_changed_file_is_never_installed_and_is_fetched_again() {
    let all = content();
    let mut changed = all.clone();
    changed[7] ^= 1;
    let dir = tempfile::tempdir().unwrap();
    let server = Server::new(vec![Answer::Serve(changed), Answer::Serve(all.clone())]);
    assert_eq!(run(dir.path(), &server.url, &all), Err(Error::Integrity));
    assert_eq!(
        fs::read_dir(dir.path()).unwrap().count(),
        1,
        "the lock only"
    );
    run(dir.path(), &server.url, &all).unwrap();
    assert!(!server.requests()[1].contains("Range"));
}

#[test]
fn a_part_left_by_a_killed_application_is_finished_or_replaced() {
    let all = content();
    let sha256 = hash(&all);
    for held in [all[..300_000].to_vec(), all.clone(), vec![9; 600_000]] {
        let dir = tempfile::tempdir().unwrap();
        let server = Server::new(vec![Answer::Serve(all.clone())]);
        let asset = Asset {
            name: "model.bin",
            bytes: all.len() as u64,
            sha256: &sha256,
            url: &server.url,
        };
        fs::write(part(dir.path(), asset), &held).unwrap();
        install(dir.path())
            .run(&[asset], || true, |_, _| {})
            .unwrap();
        assert_eq!(fs::read(dir.path().join("model.bin")).unwrap(), all);
        // A whole part asks for nothing.
        assert_eq!(server.requests().len(), usize::from(held != all));
    }
}

#[test]
fn a_cancelled_transfer_is_kept_and_resumed() {
    let all = content();
    let sha256 = hash(&all);
    let dir = tempfile::tempdir().unwrap();
    let server = Server::new(vec![Answer::Serve(all.clone())]);
    let asset = Asset {
        name: "model.bin",
        bytes: all.len() as u64,
        sha256: &sha256,
        url: &server.url,
    };
    let go = Cell::new(true);
    assert_eq!(
        install(dir.path()).run(
            &[asset],
            || go.get(),
            |received, _| {
                if received > 0 {
                    go.set(false);
                }
            }
        ),
        Err(Error::Cancelled)
    );
    let held = received(dir.path(), &[asset]);
    assert!(held > 0 && held < asset.bytes, "{held}");
    install(dir.path())
        .run(&[asset], || true, |_, _| {})
        .unwrap();
    assert!(server.requests()[1].contains(&format!("Range: bytes={held}-")));
    assert_eq!(received(dir.path(), &[asset]), asset.bytes);
}

#[test]
fn nothing_is_asked_of_the_network_without_permission() {
    let all = content();
    let sha256 = hash(&all);
    let dir = tempfile::tempdir().unwrap();
    let server = Server::new(vec![Answer::Serve(all.clone())]);
    let asset = Asset {
        name: "model.bin",
        bytes: all.len() as u64,
        sha256: &sha256,
        url: &server.url,
    };
    assert_eq!(
        install(dir.path()).run(&[asset], || false, |_, _| {}),
        Err(Error::Missing)
    );
    // A previous folder completes the pack, still without the network.
    let old = tempfile::tempdir().unwrap();
    fs::write(old.path().join("model.bin"), &all).unwrap();
    Install {
        previous: Some(old.path()),
        ..install(dir.path())
    }
    .run(&[asset], || false, |_, _| {})
    .unwrap();
    assert!(old.path().join("model.bin").exists());
    assert!(server.requests().is_empty());
    // A file which is there and wrong is told apart from an absent one.
    fs::write(dir.path().join("model.bin"), b"damaged").unwrap();
    assert_eq!(
        install(dir.path()).run(&[asset], || false, |_, _| {}),
        Err(Error::Integrity)
    );
    assert!(server.requests().is_empty());
}

#[test]
fn a_pack_is_not_ready_until_all_of_it_is() {
    let all = content();
    let sha256 = hash(&all);
    let dir = tempfile::tempdir().unwrap();
    let first = Server::new(vec![Answer::Serve(all.clone())]);
    let second = Server::new(vec![Answer::Refused]);
    let asset = |name, url| Asset {
        name,
        bytes: all.len() as u64,
        sha256: &sha256,
        url,
    };
    let pack = [asset("a.bin", &first.url), asset("b.bin", &second.url)];
    assert_eq!(
        install(dir.path()).run(&pack, || true, |_, _| {}),
        Err(Error::Network)
    );
    assert!(!dir.path().join("a.bin").exists() && !dir.path().join("b.bin").exists());
}

#[test]
fn a_second_installation_says_so_instead_of_waiting() {
    let dir = tempfile::tempdir().unwrap();
    let held = lock(dir.path(), ".lock").unwrap();
    let server = Server::new(vec![Answer::Refused]);
    assert_eq!(run(dir.path(), &server.url, &content()), Err(Error::Busy));
    drop(held);
    assert_eq!(
        run(dir.path(), &server.url, &content()),
        Err(Error::Network)
    );
}

#[test]
fn redirects_stay_within_the_allowed_hosts() {
    let all = content();
    let dir = tempfile::tempdir().unwrap();
    let target = Server::new(vec![Answer::Serve(all.clone())]);
    let followed = Server::new(vec![Answer::Redirect(target.url.clone())]);
    run(dir.path(), &followed.url, &all).unwrap();
    let elsewhere = Server::new(vec![Answer::Redirect(
        target.url.replace("127.0.0.1", "localhost"),
    )]);
    let other = tempfile::tempdir().unwrap();
    assert_eq!(run(other.path(), &elsewhere.url, &all), Err(Error::Network));
    assert_eq!(target.requests().len(), 1);
}

#[test]
fn only_https_addresses_of_the_known_hosts_are_public() {
    for url in [
        "https://github.com/a/b",
        "https://release-assets.githubusercontent.com/x?sig=1",
        "https://huggingface.co/a/b/resolve/c/d",
        "https://cas-bridge.xethub.hf.co/x",
        "https://cdn-lfs.huggingface.co/x",
    ] {
        assert!(PUBLIC.allows(url), "{url}");
    }
    for url in [
        "http://github.com/a",
        "https://github.com.example.invalid/a",
        "https://user@github.com/a",
        "https://github.com:8443/a",
        "https://evilhf.co/a",
        "https://raw.githubusercontent.com/a",
        "file:///etc/hosts",
    ] {
        assert!(!PUBLIC.allows(url), "{url}");
    }
}

/// `/dev/full` answers every write as a full disk does.
#[cfg(target_os = "linux")]
#[test]
fn a_full_disk_is_said_as_such() {
    let error = File::options()
        .write(true)
        .open("/dev/full")
        .unwrap()
        .write_all(b"x")
        .unwrap_err();
    assert_eq!(written(&error), Error::DiskFull);
}

#[cfg(unix)]
#[test]
fn a_link_in_the_place_of_a_file_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let target = dir.path().join("unrelated");
    fs::write(&target, b"keep").unwrap();
    std::os::unix::fs::symlink(&target, dir.path().join("model.bin")).unwrap();
    let server = Server::new(vec![Answer::Refused]);
    assert_eq!(run(dir.path(), &server.url, &content()), Err(Error::Local));
    assert_eq!(fs::read(&target).unwrap(), b"keep");
    assert!(server.requests().is_empty());
}

#[test]
fn the_parts_of_another_revision_go_and_nothing_else() {
    let all = content();
    let sha256 = hash(&all);
    let dir = tempfile::tempdir().unwrap();
    let asset = Asset {
        name: "model.bin",
        bytes: all.len() as u64,
        sha256: &sha256,
        url: "https://huggingface.co/new",
    };
    let old = part(
        dir.path(),
        Asset {
            url: "https://huggingface.co/old",
            ..asset
        },
    );
    let kept = [
        part(dir.path(), asset),
        dir.path().join("other.bin.0123456789abcdef.part"),
        dir.path().join("model.bin.notes.part"),
    ];
    for path in kept.iter().chain([&old]) {
        fs::write(path, b"cut").unwrap();
    }
    assert!(interrupted(dir.path(), &[asset]));
    // Another installation holds the pack: nothing is touched.
    let held = lock(dir.path(), ".lock").unwrap();
    assert_eq!(
        install(dir.path()).run(&[asset], || false, |_, _| {}),
        Err(Error::Missing)
    );
    assert!(old.exists());
    drop(held);
    assert_eq!(
        install(dir.path()).run(&[asset], || false, |_, _| {}),
        Err(Error::Missing)
    );
    assert!(!old.exists());
    assert!(kept.iter().all(|path| path.exists()));
    fs::remove_file(&kept[0]).unwrap();
    assert!(!interrupted(dir.path(), &[asset]));
}

/// Another thread starting a program holds a copy of every open descriptor
/// for a moment: a lock just released must be free all the same.
#[cfg(target_os = "linux")]
#[test]
fn a_released_lock_is_free_while_other_threads_start_processes() {
    use std::{process::Command, sync::atomic::AtomicBool, sync::atomic::Ordering};
    let dir = tempfile::tempdir().unwrap();
    let stop = Arc::new(AtomicBool::new(false));
    let flag = stop.clone();
    let starter = thread::spawn(move || {
        while !flag.load(Ordering::Relaxed) {
            Command::new("true").status().unwrap();
        }
    });
    let busy = (0..20_000)
        .filter(|_| super::lock(dir.path(), ".lock").is_err())
        .count();
    stop.store(true, Ordering::Relaxed);
    starter.join().unwrap();
    assert_eq!(busy, 0);
}

#[test]
fn unreadable_computer_certificates_leave_the_public_roots() {
    let public = webpki_roots::TLS_SERVER_ROOTS.len();
    assert_eq!(roots(Vec::new()).len(), public);
    assert_eq!(roots(vec![CertificateDer::from(vec![0; 16])]).len(), public);
}
