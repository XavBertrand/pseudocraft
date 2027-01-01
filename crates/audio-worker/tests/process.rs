//! The real process, without models: what it says when something is missing, and
//! that killing it leaves nothing. Needs `--features bench` to run unconfined.

#[cfg(not(any(feature = "bench", windows)))]
use std::io::Read;
#[cfg(any(feature = "bench", windows))]
use std::io::Write;
use std::process::{Child, Command, Stdio};
#[cfg(any(feature = "bench", windows))]
use std::sync::atomic::AtomicBool;

#[cfg(feature = "bench")]
use anonym_audio::Refusal;
#[cfg(any(feature = "bench", windows))]
use anonym_audio::protocol::{Failure, Request, SCHEMA, write_frame};
#[cfg(any(feature = "bench", windows))]
use anonym_audio::{Output, receive};

#[cfg(any(feature = "bench", windows))]
const TONE: &[u8] = include_bytes!("../../anonym-audio/tests/fixtures/tone.wav");

fn start() -> Child {
    // An empty directory: no model is there.
    let directory = std::env::temp_dir().join(format!(
        "pseudocraft-audio-empty-{}-{:?}",
        std::process::id(),
        std::thread::current().id()
    ));
    std::fs::create_dir_all(&directory).unwrap();
    Command::new(env!("CARGO_BIN_EXE_pseudocraft-audio-worker"))
        .current_dir(directory)
        .env_clear()
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap()
}

#[cfg(any(feature = "bench", windows))]
fn input(recording: &[u8]) -> Vec<u8> {
    let mut bytes = Vec::new();
    write_frame(
        &mut bytes,
        &Request {
            schema: SCHEMA,
            audio_handle: 0,
            threads: 2,
            vocabulary: vec![],
            play: false,
        },
    )
    .unwrap();
    bytes.extend_from_slice(recording);
    bytes
}

#[cfg(any(feature = "bench", windows))]
fn finish(mut child: Child) -> Result<Output, Failure> {
    let output = child.stdout.take().unwrap();
    receive(
        output,
        || child.wait().unwrap().success(),
        &AtomicBool::new(false),
        |_| {},
    )
}

#[cfg(any(feature = "bench", windows))]
fn run(input: Vec<u8>) -> Result<Output, Failure> {
    let mut child = start();
    let _ = child.stdin.take().unwrap().write_all(&input);
    finish(child)
}

#[cfg(feature = "bench")]
#[test]
fn a_missing_or_wrong_model_is_named() {
    assert_eq!(run(input(TONE)), Err(Failure::ModelUnavailable));
}

#[cfg(feature = "bench")]
#[test]
fn a_bad_recording_or_request_is_named() {
    assert_eq!(
        run(input(&TONE[..TONE.len() / 2])),
        Err(Failure::Recording(Refusal::Truncated))
    );
    assert_eq!(run(b"\x02\x00\x00\x00{}".to_vec()), Err(Failure::Protocol));
    assert_eq!(run(Vec::new()), Err(Failure::Protocol));
}

#[cfg(feature = "bench")]
#[test]
fn a_killed_process_gives_nothing() {
    let mut child = start();
    // Waiting for its request, it cannot have answered.
    let _stdin = child.stdin.take().unwrap();
    child.kill().unwrap();
    assert_eq!(finish(child), Err(Failure::Interrupted));
}

#[cfg(not(any(feature = "bench", windows)))]
#[test]
fn without_confinement_it_refuses_to_work() {
    let mut child = start();
    let mut said = Vec::new();
    child.stdout.take().unwrap().read_to_end(&mut said).unwrap();
    assert!(String::from_utf8_lossy(&said).contains("unconfined"));
    assert!(!child.wait().unwrap().success());
}

#[cfg(windows)]
#[test]
fn started_without_confinement_it_refuses_to_work() {
    assert_eq!(run(input(TONE)), Err(Failure::Unconfined));
}
