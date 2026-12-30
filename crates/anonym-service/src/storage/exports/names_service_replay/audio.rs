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
    fn save(&mut self, draft: TxtDraft, name: &str) -> Result<(String, ExportRecord), ExportError> {
        self.save_under(draft, &[], name)
    }

    fn save_under(
        &mut self,
        mut draft: TxtDraft,
        actions: &[NameAction],
        name: &str,
    ) -> Result<(String, ExportRecord), ExportError> {
        let (case, revision) = (draft.case_id.clone(), draft.revision_id.clone());
        let review = self.store.names_review(&draft, actions)?;
        let answers: Vec<_> = review
            .standard
            .identifier_reviews()
            .iter()
            .map(|item| match item.category() {
                Category::Person | Category::Organization => ReviewDecision::Mask,
                _ => ReviewDecision::Substitute,
            })
            .collect();
        let prepared = self
            .store
            .prepare_names_actions(&draft, actions, &answers)?;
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

/// `actions`, and yes to every name the review asks under them: a name the
/// dossier knows by now may be asked as any name is.
fn asked_names(case: &Case, draft: &TxtDraft, actions: &[NameAction]) -> Vec<NameAction> {
    let review = case.store.names_review(draft, actions).unwrap();
    let asked = review.map.names.iter().filter(|n| n.status == "ask");
    actions
        .iter()
        .cloned()
        .chain(asked.map(|n| NameAction::IsName { key: n.key.clone() }))
        .collect()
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
            // Set aside, not deleted: some file systems would hand the
            // freed identity to the next copy, which is refused as its source.
            Some(Recording::Missing) => {
                std::fs::rename(case.recording(), case.temp.path().join("aside.aac")).unwrap()
            }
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

#[test]
fn a_name_typed_for_a_voice_is_hidden_or_asked_and_never_left_readable() {
    for (name, said) in [
        ("Li", "Bonjour, c’est Li."),
        ("Rose", "La rose est rouge, dit Rose."),
        ("Maman", "Maman est là."),
        ("Juge", "Le Juge a dit non."),
        ("Bo Ek", "Ici Bo Ek."),
        ("Mme D.", "Mme D. écoute."),
        ("Paul Vorzan", "Oui, Paul Vorzan à l’appareil."),
    ] {
        let mut case = Case::new();
        let draft = case.draft(&turns(&[Some(said)]), &[(1, name)]);
        let projection = draft.text().to_owned();
        let label = projection.find(name).unwrap();
        let review = case.store.names_review(&draft, &[]).unwrap();
        let asked = review
            .standard
            .identifier_reviews()
            .iter()
            .any(|q| q.span().start == label);
        let (copy, _) = case.save(draft, "piece.anon.txt").unwrap();
        assert!(!copy.contains(name), "{name} (asked: {asked}): {copy}");
        if name == "Rose" {
            assert!(copy.contains("La rose est rouge"), "{copy}");
        }
    }
}

/// A role said as a voice name can be left, in every place at once.
#[test]
fn a_typed_role_is_one_question_which_can_be_left() {
    let mut case = Case::new();
    let draft = case.draft(
        &turns(&[Some("Le Juge arrive."), Some("Merci."), Some("Au revoir.")]),
        &[(1, "Juge")],
    );
    let review = case.store.names_review(&draft, &[]).unwrap();
    let rows = review.standard.identifier_reviews();
    assert_eq!(rows.len(), 3);
    assert_eq!(review.map.question_groups, [vec![0, 1, 2]]);
    // Left as any sensitive value: one confirmation covers every writing.
    let at = draft.text().find("Juge").unwrap();
    let leave = [NameAction::LeaveSensitive {
        start: at,
        end: at + "Juge".len(),
    }];
    let left = case.store.names_review(&draft, &leave).unwrap();
    assert!(left.standard.identifier_reviews().is_empty());
    assert_eq!(left.map.confirmed.len(), 3);
}

#[test]
fn a_dictated_date_and_postal_code_are_asked_whole() {
    let mut case = Case::new();
    let draft = case.draft(
        &turns(&[
            Some("Je suis né le quatre avril quatre-vingt-six."),
            Some("J’habite au douze rue des Lilas à Dole, trente-neuf mille cent."),
        ]),
        &[],
    );
    let (copy, _) = case.save(draft, "piece.anon.txt").unwrap();
    for hidden in [
        "avril",
        "quatre-vingt-six",
        "trente-neuf mille cent",
        "douze",
    ] {
        assert!(!copy.contains(hidden), "{hidden}: {copy}");
    }
}

/// Hidden, or said to be a person, a voice name takes a fictitious name: the
/// same in every label and in the next recording of the dossier.
#[test]
fn a_hidden_voice_name_takes_a_fictitious_name_of_a_person() {
    for name in ["Li", "Rose", "Bo Ek", "Mme D.", "Maman", "Juge", "Kermadec"] {
        for chosen in [false, true] {
            let mut case = Case::new();
            let mut fictitious = Vec::new();
            for copy in ["un.anon.txt", "deux.anon.txt"] {
                let draft = case.draft(
                    &turns(&[Some("Bonjour."), Some("Oui."), Some("Merci.")]),
                    &[(1, name), (2, "Vorzan")],
                );
                let original = draft.text().to_owned();
                let at = original.find(name).unwrap();
                let mut actions = if chosen {
                    vec![NameAction::Recategorize {
                        start: at,
                        end: at + name.len(),
                        category: WordKind::Person,
                    }]
                } else {
                    Vec::new()
                };
                actions = asked_names(&case, &draft, &actions);
                let (written, record) = case
                    .save_under(draft, &actions, copy)
                    .unwrap_or_else(|e| panic!("{name} {chosen} {copy}: {e:?}"));
                assert!(!written.contains(name), "{written}");
                assert!(!written.contains("DONNEE-PROTEGEE"), "{name}: {written}");
                let labels: Vec<&str> = written
                    .lines()
                    .filter(|line| !line.is_empty())
                    .map(|line| {
                        line.split_once("] ")
                            .unwrap()
                            .1
                            .split_once(" : ")
                            .unwrap()
                            .0
                    })
                    .collect();
                assert_eq!(labels.len(), 3, "{written}");
                assert_eq!(labels[0], labels[2], "{written}");
                assert_ne!(labels[0], labels[1], "{written}");
                fictitious.push((labels[0].to_owned(), labels[1].to_owned()));
                assert_eq!(
                    case.store
                        .restore_pasted(&case.id, &written)
                        .unwrap()
                        .plain_text,
                    original
                );
            }
            assert_eq!(fictitious[0], fictitious[1], "{name} {chosen}");
        }
    }
}

/// A voice name is a name of the dossier like any other: a text file added
/// before or after the recording shares its fictitious name.
#[test]
fn a_voice_name_and_a_text_file_of_the_dossier_share_their_fictitious_name() {
    for name in ["Kermadec", "Paul Vorzan", "Li", "Rose"] {
        for recording_first in [true, false] {
            let mut case = Case::new();
            let source = case.temp.path().join("piece.txt");
            std::fs::write(&source, format!("Monsieur {name} est présent.\n")).unwrap();
            let mut copies = Vec::new();
            for recording in [recording_first, !recording_first] {
                let draft = if recording {
                    case.draft(&turns(&[Some("Bonjour.")]), &[(1, name)])
                } else {
                    let expected = case.active();
                    case.store
                        .txt_inspection(&case.id, &expected)
                        .unwrap()
                        .inspect_loaded_names(text_input(&source), &mut Injected(&[], None))
                        .unwrap()
                };
                let actions = asked_names(&case, &draft, &[]);
                let out = if recording { "son.txt" } else { "texte.txt" };
                let copy = case.save_under(draft, &actions, out);
                let copy = copy
                    .unwrap_or_else(|e| panic!("{name} {recording}: {e:?}"))
                    .0;
                assert!(!copy.contains(name), "{copy}");
                copies.push((recording, copy));
            }
            copies.sort();
            let (text, sound) = (&copies[0].1, &copies[1].1);
            let fictitious = sound.split_once("] ").unwrap().1;
            let fictitious = fictitious.split_once(" : ").unwrap().0;
            assert!(text.contains(fictitious), "{name}: {sound} / {text}");
        }
    }
}

/// What a phone writes, HE-AAC in an MP4, under the name of bare AAC: the
/// content decides how it is read. No model and no worker here: the sound is
/// read by the function the confined process transcribes and plays with, and
/// the words are invented.
#[test]
fn a_phone_recording_named_as_bare_aac_goes_from_import_to_correction() {
    const HE_CORE: &[u8] = include_bytes!("../../../../../anonym-audio/tests/fixtures/core24.m4a");
    let mut bytes = HE_CORE.to_vec();
    let at = bytes
        .windows(5)
        .position(|w| w == [0x13, 0x08, 0x56, 0xe5, 0x00])
        .unwrap();
    // Declared as HE-AAC; the file holds no real SBR data.
    bytes[at..at + 5].copy_from_slice(&[0x2b, 0x09, 0x88, 0x00, 0x00]);
    let mut case = Case::new();
    std::fs::write(case.recording(), &bytes).unwrap();
    assert!(matches!(
        crate::document::load(&case.recording()).unwrap(),
        crate::document::Loaded::Audio(_)
    ));
    let mut heard = 0;
    let decoded = anonym_audio::decode(
        std::io::Cursor::new(bytes),
        anonym_audio::Limits::default(),
        |chunk| {
            heard += chunk.len() as u64;
            std::ops::ControlFlow::Continue(())
        },
    )
    .unwrap();
    assert_eq!(decoded.samples, heard);
    assert!((1_950..2_200).contains(&decoded.duration_ms()));

    let draft = case.draft(&turns(&[Some("Ici Paul Vorzan.")]), &[(1, "Paul Vorzan")]);
    let projection = draft.text().to_owned();
    let (copy, record) = case.save(draft, "piece.anon.md").unwrap();
    assert!(!copy.contains("Vorzan"), "{copy}");
    let restored = case.store.restore_pasted(&case.id, &copy).unwrap();
    assert_eq!(restored.plain_text, projection);
    let active = case.active();
    let (again, _, _) = case
        .store
        .reopen_review(&case.id, &active, &record.id)
        .unwrap();
    assert_eq!(again.recording_lost(), None);
    assert_eq!(case.save(again, "piece.anon.md").unwrap().0, copy);
}
