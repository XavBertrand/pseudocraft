//! An accepted transcript through the review by name, its copies and their
//! correction. Every recording and value is invented: a tone, and typed text.
use super::*;
use crate::audio::{Recording, Turn, transcribed};
use std::collections::HashMap;

const TONE: &[u8] = include_bytes!("../../../../../anonym-audio/tests/fixtures/tone.aac");
const NUMBER: &str = "zéro six douze trente quatre cinquante six soixante dix huit";

struct Case {
    temp: tempfile::TempDir,
    store: Store,
    id: String,
}

fn turns(texts: &[Option<&str>]) -> Vec<Turn> {
    texts
        .iter()
        .enumerate()
        .map(|(at, text)| Turn {
            start_ms: at as u64 * 100,
            voice: Some(at as u8 % 2 + 1),
            text: text.map(str::to_owned),
        })
        .collect()
}

impl Case {
    fn new() -> Self {
        let temp = tempfile::tempdir().unwrap();
        let mut store = open(&temp.path().join("cases.db"));
        let id = store.create_case("synthetique").unwrap().id;
        std::fs::write(temp.path().join("piece.aac"), TONE).unwrap();
        Case { temp, store, id }
    }

    fn recording(&self) -> std::path::PathBuf {
        self.temp.path().join("piece.aac")
    }

    fn active(&self) -> String {
        self.store.case(&self.id).unwrap().active_revision
    }

    fn draft(&mut self, turns: &[Turn], names: &[(u8, &str)]) -> TxtDraft {
        let names: HashMap<u8, String> = names
            .iter()
            .map(|&(voice, name)| (voice, name.to_owned()))
            .collect();
        let review = transcribed(&self.recording(), 60_000)
            .accept(turns, &names)
            .unwrap();
        let expected = self.active();
        self.store
            .txt_inspection(&self.id, &expected)
            .unwrap()
            .inspect_audio(review, &mut Injected(&[], None))
            .unwrap()
    }

    /// The copy under the answers a user gets by default, as `.md` or `.txt`.
    fn save(
        &mut self,
        mut draft: TxtDraft,
        name: &str,
    ) -> Result<(String, ExportRecord), ExportError> {
        let (case, revision) = (draft.case_id.clone(), draft.revision_id.clone());
        let review = self.store.names_review(&draft, &[])?;
        let answers: Vec<_> = review
            .standard
            .identifier_reviews()
            .iter()
            .map(|item| match item.category() {
                Category::Person | Category::Organization => ReviewDecision::Mask,
                _ => ReviewDecision::Substitute,
            })
            .collect();
        let prepared = self.store.prepare_names_actions(&draft, &[], &answers)?;
        let basis = anonym_core::txt::ReviewBasis::capture_names(draft.report()).unwrap();
        draft
            .record_review(basis, zeroize::Zeroizing::new("edits".into()))
            .unwrap();
        *draft.report_mut() = prepared;
        self.store.preview_txt(&case, &revision, &mut draft)?;
        let target = self.temp.path().join(name);
        if target.exists() {
            draft.confirm_replacement(&target).unwrap();
        }
        let record = if name.ends_with(".md") {
            self.store
                .export_ocr_markdown(&case, &revision, draft, &target)?
        } else {
            self.store.export_txt(&case, &revision, draft, &target)?
        };
        Ok((std::fs::read_to_string(target).unwrap(), record))
    }
}

fn spoken() -> Vec<Turn> {
    turns(&[
        Some("Bonjour Monsieur Vorzanek, je suis bien avec Madame Kermadec ?"),
        Some(&format!("Oui, mon numéro est le {NUMBER}, notez.")),
        None,
        Some("Je l'épelle : K, E, R, M, A, D, E, C."),
        Some("Madame Kermadek reviendra lundi."),
    ])
}

#[test]
fn a_transcript_is_reviewed_copied_restored_and_corrected_without_its_recording() {
    let mut case = Case::new();
    let draft = case.draft(&spoken(), &[(2, "Kermadec")]);
    assert!(draft.is_audio() && draft.is_names());
    assert_eq!(draft.recording_lost(), None);
    let projection = draft.text().to_owned();
    // What a selection may not touch: a label, a timestamp.
    let label = projection.find("Intervenant 1").unwrap();
    assert!(
        case.store
            .names_review(
                &draft,
                &[NameAction::HidePassage {
                    start: label,
                    end: label + "Intervenant".len(),
                }],
            )
            .is_err()
    );
    let (copy, record) = case.save(draft, "piece.anon.md").unwrap();
    for hidden in ["Vorzanek", "Kermadec", "Kermadek", "soixante", "K, E, R"] {
        assert!(!copy.contains(hidden), "{hidden}: {copy}");
    }
    for kept in [
        "**[00:00:00] Intervenant 1** :",
        "**[00:00:00] ",
        "\\[passage non transcrit]",
        "reviendra lundi.",
    ] {
        assert!(copy.contains(kept), "{kept}: {copy}");
    }
    assert_eq!(record.document.format, "audio");
    // The exact copy gives back the accepted text, without a question.
    let restored = case.store.restore_pasted(&case.id, &copy).unwrap();
    assert_eq!(restored.plain_text, projection);

    // With the recording, then without it, then with another one in its place:
    // the same sealed transcript gives the same copy.
    let operation = record.id.clone();
    for state in [None, Some(Recording::Missing), Some(Recording::Changed)] {
        match state {
            Some(Recording::Missing) => std::fs::remove_file(case.recording()).unwrap(),
            Some(Recording::Changed) => {
                std::fs::write(case.recording(), [TONE, TONE].concat()).unwrap()
            }
            _ => {}
        }
        let active = case.active();
        let (again, _, _) = case
            .store
            .reopen_review(&case.id, &active, &operation)
            .unwrap();
        assert_eq!(again.recording_lost(), state);
        assert_eq!(again.text(), projection);
        let (corrected, record) = case.save(again, "piece.anon.md").unwrap();
        assert_eq!(corrected, copy);
        assert_eq!(record.document.statistics.get("audio_model_set"), Some(&1));
        assert_eq!(
            record.document.statistics.contains_key("recording_lost"),
            state.is_some()
        );
    }
}

#[test]
fn a_first_copy_takes_the_recording_it_was_made_from() {
    for change in [true, false] {
        let mut case = Case::new();
        let draft = case.draft(&spoken(), &[]);
        if change {
            std::fs::write(case.recording(), [TONE, TONE].concat()).unwrap();
        } else {
            std::fs::remove_file(case.recording()).unwrap();
        }
        assert!(matches!(
            case.save(draft, "piece.anon.txt"),
            Err(ExportError::SourceChanged)
        ));
    }
}

#[test]
fn the_text_copy_keeps_its_labels_and_hides_the_same() {
    let mut case = Case::new();
    let draft = case.draft(&spoken(), &[]);
    let (copy, _) = case.save(draft, "piece.anon.txt").unwrap();
    assert!(
        copy.starts_with("[00:00:00] Intervenant 1 : Bonjour"),
        "{copy}"
    );
    assert!(!copy.contains("soixante") && !copy.contains("**"), "{copy}");
}

/// The permission to correct without a source is for recordings only.
#[test]
fn a_text_file_still_needs_its_source_to_be_corrected() {
    let mut case = Case::new();
    let source = case.temp.path().join("note.txt");
    std::fs::write(&source, "Monsieur Vorzanek est venu.").unwrap();
    let expected = case.active();
    let draft = case
        .store
        .txt_inspection(&case.id, &expected)
        .unwrap()
        .inspect_loaded_names(text_input(&source), &mut Injected(&[], None))
        .unwrap();
    let (_, record) = case.save(draft, "note.anon.txt").unwrap();
    std::fs::remove_file(&source).unwrap();
    let active = case.active();
    let (again, _, _) = case
        .store
        .reopen_review(&case.id, &active, &record.id)
        .unwrap();
    assert!(!again.is_audio());
    // Refused as soon as the review is read, as before.
    assert!(case.save(again, "note.anon.txt").is_err());
}

#[test]
fn an_acceptance_which_is_not_of_this_recording_is_refused() {
    let case = Case::new();
    let session = transcribed(&case.recording(), 1_000);
    let none = HashMap::new();
    assert!(session.accept(&turns(&[Some("  ")]), &none).is_err());
    let late = [Turn {
        start_ms: 2_000,
        voice: None,
        text: Some("a".into()),
    }];
    assert!(session.accept(&late, &none).is_err());
    let colon = HashMap::from([(1, "Me : X".to_owned())]);
    assert!(session.accept(&turns(&[Some("a")]), &colon).is_err());
}
