use super::*;
use crate::model_store::tests::{Answer, LOCAL, Server};
use sha2::{Digest, Sha256};
use std::fs;

const CONTENT: &[u8] = b"invented model bytes";

fn pin(revision: Option<&str>) -> Pin {
    Pin {
        schema: 1,
        repository: Some("owner/model".into()),
        revision: revision.map(Into::into),
        files: vec![File {
            name: "model.bin".into(),
            bytes: CONTENT.len() as u64,
            sha256: format!("{:x}", Sha256::digest(CONTENT)),
        }],
    }
}

const COMMIT: &str = "0123456789abcdef0123456789abcdef01234567";

/// The files the runtime opens are pinned, and no other address than a whole
/// commit is ever built.
#[test]
fn the_embedded_pack_holds_what_the_detector_opens() {
    let names: Vec<_> = PIN.files.iter().map(|file| file.name.as_str()).collect();
    for name in [
        "tokenizer.json",
        "boundary_manifest.json",
        "encoder_fp32.onnx",
        "routed_gather_fp32.onnx",
        "boundary_head_L64_fp32.onnx",
        "boundary_head_L128_fp32.onnx.data",
        "boundary_head_L256_fp32.onnx.data",
        "LICENSE",
        "NOTICE",
    ] {
        assert!(names.contains(&name), "{name}");
    }
    assert!(PIN.files.iter().all(|file| file.sha256.len() == 64));
    assert!(bytes() > 1_100_000_000);
    assert!(PIN.revision.is_none() || addresses(&PIN, "").is_some());
}

#[test]
fn only_a_whole_commit_is_an_address() {
    for revision in [None, Some("main"), Some("0123456"), Some("v1.0")] {
        assert!(addresses(&pin(revision), "https://huggingface.co").is_none());
    }
    assert_eq!(
        addresses(&pin(Some(COMMIT)), "https://huggingface.co").unwrap(),
        [format!(
            "https://huggingface.co/owner/model/resolve/{COMMIT}/model.bin"
        )]
    );
}

#[test]
fn an_unpublished_pack_is_only_imported_from_a_folder() {
    let dir = tempfile::tempdir().unwrap();
    let unpublished = pin(None);
    let at = (&unpublished, "http://127.0.0.1:9", LOCAL);
    let run = |previous, allowed| install(at, dir.path(), previous, || allowed, |_, _| {});
    assert_eq!(run(None, false), Err(Error::Missing));
    assert_eq!(run(None, true), Err(Error::Unpublished));
    let source = tempfile::tempdir().unwrap();
    fs::write(source.path().join("model.bin"), b"invented model byteS").unwrap();
    assert_eq!(run(Some(source.path()), false), Err(Error::Missing));
    assert!(!dir.path().join("model.bin").exists());
    fs::write(source.path().join("model.bin"), CONTENT).unwrap();
    run(Some(source.path()), false).unwrap();
    assert_eq!(fs::read(dir.path().join("model.bin")).unwrap(), CONTENT);
    assert_eq!(run(None, false), Ok(()));
}

#[test]
fn a_published_pack_is_fetched_from_its_commit_and_only_on_request() {
    let server = Server::new(vec![Answer::Serve(CONTENT.to_vec())]);
    let base = server.url.trim_end_matches("/model.bin");
    let published = pin(Some(COMMIT));
    let at = (&published, base, LOCAL);
    let dir = tempfile::tempdir().unwrap();
    assert_eq!(
        install(at, dir.path(), None, || false, |_, _| {}),
        Err(Error::Missing)
    );
    assert!(server.requests().is_empty());
    install(at, dir.path(), None, || true, |_, _| {}).unwrap();
    assert!(
        server.requests()[0].starts_with(&format!("GET /owner/model/resolve/{COMMIT}/model.bin "))
    );
}
