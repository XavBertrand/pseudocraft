//! Invented recordings only: a tone from the decoder's fixtures.

use super::*;
use crate::document::{self, Loaded};

const TONE: &[u8] = include_bytes!("../../../anonym-audio/tests/fixtures/tone.aac");

fn input(name: &str, bytes: &[u8]) -> Result<AudioInput, crate::PdfInspectionError> {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().canonicalize().unwrap().join(name);
    std::fs::write(&path, bytes).unwrap();
    match document::load(&path)? {
        Loaded::Audio(input) => Ok(input),
        _ => panic!("not the audio route"),
    }
}

#[test]
fn every_audio_extension_takes_the_audio_route_without_reading_the_content() {
    for extension in EXTENSIONS {
        let name = format!("piece.{}", extension.to_uppercase());
        let input = input(&name, TONE).unwrap();
        assert_eq!(input.digest, <[u8; 32]>::from(Sha256::digest(TONE)));
    }
}

fn settings() -> Settings {
    let nowhere = std::env::temp_dir().join("pseudocraft-audio-absent");
    Settings {
        worker: nowhere.join("worker"),
        models: nowhere,
        vocabulary: Vec::new(),
        threads: 2,
    }
}

#[test]
fn a_cancelled_transcription_starts_nothing() {
    let result = transcribe(
        input("piece.aac", TONE).unwrap(),
        &settings(),
        &AtomicBool::new(true),
        |_| panic!("no progress"),
    );
    assert_eq!(result.err(), Some(Failure::Cancelled));
}

#[test]
fn without_its_worker_nothing_is_transcribed() {
    let result = transcribe(
        input("piece.aac", TONE).unwrap(),
        &settings(),
        &AtomicBool::new(false),
        |_| panic!("no progress"),
    );
    // Windows first checks what it would run; elsewhere nothing can confine it.
    let refusal = if cfg!(windows) {
        Failure::WorkerUnverified
    } else {
        Failure::Unconfined
    };
    assert_eq!(result.err(), Some(refusal));
}

#[test]
fn a_session_holds_the_assembled_words_of_one_recording() {
    let source = input("piece.aac", TONE).unwrap();
    let word = |text: &str, at: u64| anonym_audio::Word {
        text: text.into(),
        start_ms: at,
        end_ms: at + 300,
    };
    let output = Output {
        duration_ms: 2_000,
        words: vec![word("bonjour", 100), word("maître", 500)],
        spans: vec![anonym_audio::VoiceSpan {
            voice: 7,
            start_ms: 0,
            end_ms: 2_000,
        }],
    };
    let session = AudioSession::new(source.source, source.digest, &output);
    assert_eq!(session.duration_ms(), 2_000);
    let paragraphs = session.paragraphs();
    assert_eq!(paragraphs.len(), 1);
    assert_eq!(paragraphs[0].text.as_deref(), Some("bonjour maître"));
    assert_eq!((paragraphs[0].start_ms, paragraphs[0].end_ms), (100, 800));
    assert_eq!(paragraphs[0].voice, Some(1));
    assert_eq!(session.source().1, source.digest);
}

#[test]
fn only_the_pinned_worker_is_accepted() {
    let directory = tempfile::tempdir().unwrap();
    let source = directory.path().join("worker");
    std::fs::write(&source, b"abc").unwrap();
    let pin = "BA7816BF8F01CFEA414140DE5DAE2223B00361A396177A9CB410FF61F20015AD";
    let copy = |name: &str, pin| verified_copy(&source, &directory.path().join(name), pin);
    assert!(copy("pinned", Some(pin)).is_ok());
    for (name, wrong) in [("none", None), ("other", Some("00")), ("empty", Some(""))] {
        assert_eq!(
            copy(name, wrong).err(),
            Some(Failure::WorkerUnverified),
            "{name}"
        );
    }
}

#[test]
fn expected_names_are_cut_down_to_what_the_process_accepts() {
    let names = [" Le  Goff ", "Le Goff", "", "a\u{1}b", "Marcadec"].map(String::from);
    assert_eq!(vocabulary(names), ["Le Goff", "Marcadec"]);
    assert_eq!(vocabulary(["x".repeat(200)]), Vec::<String>::new());
    assert_eq!(
        vocabulary((0..500).map(|n| n.to_string())).len(),
        MAX_VOCABULARY
    );
}

/// The whole confined route, on Windows, with the real worker and models:
/// `PSEUDOCRAFT_AUDIO_WORKER`, `..._MODELS` and `..._RECORDING` name them.
#[cfg(windows)]
#[test]
#[ignore = "needs the worker, the models and a recording"]
fn a_real_recording_is_transcribed_confined_and_cancelled() {
    let var = |name: &str| PathBuf::from(std::env::var_os(name).expect(name));
    let settings = Settings {
        worker: var("PSEUDOCRAFT_AUDIO_WORKER"),
        models: var("PSEUDOCRAFT_AUDIO_MODELS"),
        vocabulary: Vec::new(),
        threads: 6,
    };
    let recording = var("PSEUDOCRAFT_AUDIO_RECORDING");
    let open = || match document::load(&recording).unwrap() {
        Loaded::Audio(input) => input,
        _ => panic!("not a recording"),
    };
    let staged = || {
        std::fs::read_dir(std::env::temp_dir())
            .unwrap()
            .filter_map(Result::ok)
            .filter(|entry| {
                let name = entry.file_name();
                name.to_string_lossy().starts_with("PseudoCraft.AUDIO.")
            })
            .count()
    };
    let before = staged();
    let mut last = None;
    let session = transcribe(open(), &settings, &AtomicBool::new(false), |progress| {
        last = Some(progress.stage);
    })
    .unwrap();
    assert_eq!(last, Some(Stage::Words));
    assert!(!session.paragraphs().is_empty());
    println!("duration_ms={}", session.duration_ms());
    let sound = session
        .play(1_000, 3_000, &settings, &AtomicBool::new(false))
        .unwrap();
    assert_eq!(sound.len(), 32_000);
    assert!(sound.iter().any(|sample| sample.unsigned_abs() > 500));
    let other = Settings {
        worker: recording.clone(),
        models: settings.models.clone(),
        vocabulary: Vec::new(),
        threads: 6,
    };
    assert_eq!(
        session
            .play(0, 1_000, &other, &AtomicBool::new(false))
            .err(),
        Some(Failure::WorkerUnverified)
    );

    let cancelled = AtomicBool::new(false);
    let asked = std::cell::Cell::new(None);
    let result = transcribe(open(), &settings, &cancelled, |_| {
        if asked.get().is_none() {
            asked.set(Some(std::time::Instant::now()));
            cancelled.store(true, Ordering::Release);
        }
    });
    assert_eq!(result.err(), Some(Failure::Cancelled));
    let stopped = asked.get().expect("progress").elapsed();
    println!("stopped in {} ms", stopped.as_millis());
    assert!(stopped < std::time::Duration::from_secs(2));
    assert_eq!(staged(), before, "a staging directory stayed");
}
