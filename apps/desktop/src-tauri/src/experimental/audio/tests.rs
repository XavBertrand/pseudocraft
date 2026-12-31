//! The rules of what waits where, without any recording or process.

use super::*;

fn dossier(id: &str) -> Dossier {
    Dossier {
        id: id.into(),
        name: format!("Dossier {id}"),
    }
}

fn running(audio: &mut Audio, id: u32, case: &str) -> Arc<AtomicBool> {
    let cancelled = Arc::new(AtomicBool::new(false));
    audio.running = Some(Running {
        id,
        dossier: dossier(case),
        cancelled: Arc::clone(&cancelled),
        progress: None,
        started: Instant::now(),
        stage_started: Instant::now(),
    });
    cancelled
}

fn json(audio: &Audio, open: &str) -> serde_json::Value {
    serde_json::to_value(status_of(audio, Some(&dossier(open)))).unwrap()
}

#[test]
fn a_run_goes_on_elsewhere_and_its_outcome_waits_in_its_own_dossier() {
    let mut audio = Audio::default();
    running(&mut audio, 1, "a");
    assert_eq!(json(&audio, "a")["running"]["here"], true);
    let other = json(&audio, "b");
    assert_eq!(other["running"]["here"], false);
    assert_eq!(other["running"]["caseName"], "Dossier a");
    assert_eq!(other["here"], serde_json::Value::Null);
    assert!(audio.would_lose());

    audio.finish(1, Err(Failure::Engine));
    assert!(!audio.is_running());
    assert_eq!(json(&audio, "a")["here"]["kind"], "refused");
    assert_eq!(json(&audio, "b")["here"], serde_json::Value::Null);
    // A refusal is nothing to lose.
    assert!(!audio.would_lose());
}

#[test]
fn a_cancelled_run_or_a_deleted_dossier_leaves_nothing() {
    let mut audio = Audio::default();
    let cancelled = running(&mut audio, 1, "a");
    audio.forget("b");
    assert!(!cancelled.load(Ordering::Acquire));
    audio.forget("a");
    assert!(cancelled.load(Ordering::Acquire));
    audio.finish(1, Err(Failure::Cancelled));
    assert!(!audio.is_running());
    assert!(audio.waiting.is_empty());
}

#[test]
fn a_late_end_of_an_earlier_run_changes_nothing() {
    let mut audio = Audio::default();
    running(&mut audio, 2, "a");
    audio.finish(1, Err(Failure::Engine));
    assert!(audio.is_running());
    assert!(audio.waiting.is_empty());
}

#[test]
fn a_transcript_waiting_to_be_read_is_not_replaced_without_being_given_up() {
    let mut audio = Audio::default();
    running(&mut audio, 1, "a");
    assert!(matches!(
        audio.accepts("b"),
        Err(Error::TranscriptionRunning)
    ));
    // A refusal is not worth keeping.
    audio.finish(1, Err(Failure::Engine));
    assert!(audio.accepts("a").is_ok());
}

#[test]
fn sound_is_handed_out_by_bounded_stretches() {
    let sound: Vec<i16> = (0..3_000_000).map(|n| (n % 100) as i16).collect();
    assert_eq!(stretch(&sound, 0, 1_000).len(), 32_000);
    assert_eq!(stretch(&sound, 0, u64::MAX).len(), 2 * 120_000 * 16);
    // The next stretch starts where the longest one ended.
    assert_eq!(
        stretch(&sound, 120_000, u64::MAX).len(),
        2 * (3_000_000 - 1_920_000)
    );
    for (start, end) in [(500_000, 600_000), (u64::MAX, u64::MAX), (10, 5)] {
        assert!(stretch(&sound, start, end).is_empty(), "{start} {end}");
    }
}

/// What the screen sends to `accept_audio`. The command itself takes a window
/// and the detection model, which no test here has.
#[test]
fn the_paragraphs_the_screen_accepts_are_read_as_it_writes_them() {
    let sent = serde_json::json!([
        { "startMs": 1200, "voice": 2, "text": "Bonjour." },
        { "startMs": 3400, "voice": null, "text": null },
    ]);
    let read: Vec<Accepted> = serde_json::from_value(sent).unwrap();
    assert_eq!((read[0].start_ms, read[0].voice), (1200, Some(2)));
    assert_eq!(read[0].text.as_deref(), Some("Bonjour."));
    assert!(read[1].voice.is_none() && read[1].text.is_none());
    let unknown = serde_json::json!({ "startMs": 0, "voice": 1, "text": "a", "path": "x" });
    assert!(serde_json::from_value::<Accepted>(unknown).is_err());
}
