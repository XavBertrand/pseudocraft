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
        draft: TxtDraft,
        actions: &[NameAction],
        name: &str,
    ) -> Result<(String, ExportRecord), ExportError> {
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
        self.save_answered(draft, actions, &answers, name)
    }

    fn save_answered(
        &mut self,
        mut draft: TxtDraft,
        actions: &[NameAction],
        answers: &[ReviewDecision],
        name: &str,
    ) -> Result<(String, ExportRecord), ExportError> {
        let (case, revision) = (draft.case_id.clone(), draft.revision_id.clone());
        let prepared = self.store.prepare_names_actions(&draft, actions, answers)?;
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
                let (written, _) = case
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

/// The user corrects the transcript of an open review: the next draft, and
/// their choices carried onto it.
fn corrected(
    case: &mut Case,
    draft: &TxtDraft,
    actions: &[NameAction],
    answers: &[ReviewDecision],
    change: impl FnOnce(&mut Vec<Turn>),
) -> (TxtDraft, crate::Carried) {
    let choices = case.store.names_choices(draft, actions, answers).unwrap();
    let (session, names, _) = draft.transcript().unwrap();
    let mut turns: Vec<Turn> = session
        .paragraphs(&[])
        .into_iter()
        .map(|p| Turn {
            start_ms: p.start_ms,
            voice: p.voice,
            text: p.text,
        })
        .collect();
    change(&mut turns);
    let review = session.accept(&turns, &names).unwrap();
    let expected = case.active();
    let mut next = case
        .store
        .txt_inspection(&case.id, &expected)
        .unwrap()
        .inspect_audio(review, &mut Injected(&[], None))
        .unwrap();
    next.take_over(draft);
    let carried = case.store.carry_choices(&choices, &mut next).unwrap();
    (next, carried)
}

fn rewrite(from: &'static str, to: &'static str) -> impl FnOnce(&mut Vec<Turn>) {
    move |turns| {
        for turn in turns {
            turn.text = turn.text.take().map(|text| text.replace(from, to));
        }
    }
}

/// The copy under the carried choices, unanswered questions hidden.
fn copy_of(case: &mut Case, draft: TxtDraft, carried: &crate::Carried, name: &str) -> String {
    let review = case.store.names_review(&draft, &carried.actions).unwrap();
    let answers: Vec<_> = review
        .standard
        .identifier_reviews()
        .iter()
        .zip(&carried.answers)
        .map(|(item, answer)| {
            answer.unwrap_or(match item.category() {
                Category::Person | Category::Organization => ReviewDecision::Mask,
                _ => ReviewDecision::Substitute,
            })
        })
        .collect();
    case.save_answered(draft, &carried.actions, &answers, name)
        .unwrap()
        .0
}

fn hide(draft: &TxtDraft, word: &str) -> NameAction {
    let start = draft.text().find(word).unwrap();
    NameAction::HidePassage {
        start,
        end: start + word.len(),
    }
}

#[test]
fn a_hidden_word_follows_its_correction_and_never_shows_again() {
    // One review at a time, as the window holds it.
    let open = || {
        let mut case = Case::new();
        let said = [
            Some("Le dossier Vauselin est prêt."),
            Some("Nous verrons Vauselin demain."),
        ];
        let draft = case.draft(&turns(&said), &[]);
        let actions = vec![hide(&draft, "Vauselin")];
        (case, draft, actions)
    };

    // Unchanged: the same actions on the same text, nothing to look at.
    let (mut case, draft, actions) = open();
    let (same, carried) = corrected(&mut case, &draft, &actions, &[], |_| {});
    assert_eq!(same.text(), draft.text());
    assert_eq!(carried.actions, actions);
    assert!(carried.again.is_empty(), "{:?}", carried.again);

    // Spelled right: the choice follows.
    let (mut case, draft, actions) = open();
    let (next, carried) = corrected(
        &mut case,
        &draft,
        &actions,
        &[],
        rewrite("Vauselin", "Vauzelin"),
    );
    let copy = copy_of(&mut case, next, &carried, "un.txt");
    assert!(!copy.contains("Vauzelin"), "{copy}");

    // Written altogether otherwise: asked, and said so.
    let (mut case, draft, actions) = open();
    let (next, carried) = corrected(
        &mut case,
        &draft,
        &actions,
        &[],
        rewrite("Vauselin", "Brissac"),
    );
    assert!(
        carried.again.iter().any(|w| w == "Brissac"),
        "{:?}",
        carried.again
    );
    let copy = copy_of(&mut case, next, &carried, "deux.txt");
    assert!(
        !copy.contains("Brissac") && !copy.contains("Vauselin"),
        "{copy}"
    );

    // One paragraph added, one removed, a voice renamed.
    let (mut case, draft, actions) = open();
    let (next, carried) = corrected(&mut case, &draft, &actions, &[], |turns| {
        turns.remove(0);
        let mut added = turns[0].clone();
        added.text = Some("Bien, à demain.".into());
        turns.push(added);
        turns[0].voice = Some(3);
    });
    let copy = copy_of(&mut case, next, &carried, "trois.txt");
    assert!(!copy.contains("Vauselin"), "{copy}");
}

#[test]
fn a_word_left_readable_does_not_let_another_one_through() {
    let mut case = Case::new();
    let draft = case.draft(&turns(&[Some("Marius signe demain.")]), &[(1, "Marius")]);
    let review = case.store.names_review(&draft, &[]).unwrap();
    let answers = vec![ReviewDecision::Keep; review.standard.identifier_reviews().len()];
    assert!(!answers.is_empty());

    // Left readable, and written the same: still left.
    let (next, carried) = corrected(&mut case, &draft, &[], &answers, rewrite("demain", "lundi"));
    assert!(
        carried
            .answers
            .iter()
            .any(|a| matches!(a, Some(ReviewDecision::Keep))),
        "{:?}",
        carried.again
    );
    drop(next);

    // Another word in its place is asked anew.
    let (_, carried) = corrected(
        &mut case,
        &draft,
        &[],
        &answers,
        rewrite("Marius signe", "Octave signe"),
    );
    assert!(
        !carried
            .answers
            .iter()
            .skip(1)
            .any(|a| matches!(a, Some(ReviewDecision::Keep))),
        "{:?}",
        carried.again
    );
}

#[test]
fn a_saved_copy_is_reopened_corrected_and_both_copies_restore() {
    let mut case = Case::new();
    let said = [Some("Le dossier Vauselin est prêt, rendez-vous lundi.")];
    let draft = case.draft(&turns(&said), &[(1, "Camille Aubrac")]);
    let actions = vec![hide(&draft, "Vauselin")];
    let spoken = draft.text().to_owned();
    let (first, record) = case.save_under(draft, &actions, "un.txt").unwrap();

    for (round, lost) in [(0, None), (1, Some(Recording::Missing))] {
        if lost.is_some() {
            std::fs::remove_file(case.recording()).unwrap();
        }
        let expected = case.active();
        let (draft, ..) = case
            .store
            .reopen_review(&case.id, &expected, &record.id)
            .unwrap();
        assert_eq!(draft.text(), spoken);
        let (session, names, recording) = draft.transcript().unwrap();
        assert_eq!(recording, lost.unwrap_or(Recording::Present));
        assert_eq!(names.values().collect::<Vec<_>>(), ["Camille Aubrac"]);
        assert_eq!(session.paragraphs(&[]).len(), 1);
        let (next, carried) = corrected(
            &mut case,
            &draft,
            &actions,
            &[],
            rewrite("Vauselin", "Vauzelin"),
        );
        let text = next.text().to_owned();
        let name = format!("nouveau-{round}.txt");
        let copy = copy_of(&mut case, next, &carried, &name);
        assert!(
            !copy.contains("Vauzelin") && !copy.contains("Aubrac"),
            "{copy}"
        );
        assert_eq!(
            case.store
                .restore_pasted(&case.id, &copy)
                .unwrap()
                .plain_text,
            text
        );
    }
    assert_eq!(
        case.store
            .restore_pasted(&case.id, &first)
            .unwrap()
            .plain_text,
        spoken
    );
}

#[test]
fn a_text_file_has_no_transcript_to_correct() {
    let case = Case::new();
    let path = case.temp.path().join("note.txt");
    std::fs::write(&path, "Le dossier est prêt.").unwrap();
    let expected = case.active();
    let draft = case
        .store
        .txt_inspection(&case.id, &expected)
        .unwrap()
        .inspect_txt(&path, &mut Injected(&[], None))
        .unwrap();
    assert!(draft.transcript().is_none());
}

/// Words hidden and left, corrected at random: none of those hidden is ever
/// written in the copy made under what was carried.
#[test]
fn no_hidden_word_comes_back_after_random_corrections() {
    const WORDS: [&str; 10] = [
        "Vauselin", "Vauzelin", "Brissac", "Orbec", "Tanguy", "dossier", "demain", "Lundi",
        "signe", "la",
    ];
    let mut seed = 7u64;
    let mut pick = move |below: usize| {
        seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
        (seed >> 33) as usize % below
    };
    for round in 0..12 {
        let mut case = Case::new();
        let mut draft = case.draft(
            &turns(&[
                Some("Le dossier Vauselin avance bien."),
                Some("Nous voyons Orbec demain avec Brissac."),
                Some("Vauselin signe Lundi."),
            ]),
            &[],
        );
        let mut actions: Vec<NameAction> = ["Vauselin", "Orbec", "Brissac"]
            .iter()
            .map(|word| hide(&draft, word))
            // Some are names the engine replaces by itself, and takes no hiding of.
            .filter(|action| {
                case.store
                    .names_review(&draft, std::slice::from_ref(action))
                    .is_ok()
            })
            .collect();
        assert!(!actions.is_empty());
        // Or a category of the user's choosing.
        let kinds = [
            WordKind::Person,
            WordKind::Place,
            WordKind::Organization,
            WordKind::Address,
        ];
        for (at, action) in actions.iter_mut().enumerate() {
            if let NameAction::HidePassage { start, end } = *action
                && (round + at) % 3 != 0
            {
                *action = NameAction::HideAs {
                    start,
                    end,
                    category: kinds[(round + at) % 4],
                };
            }
        }
        let mut answers = Vec::new();
        let mut secrets = vec!["Vauselin".to_owned(), "Orbec".into(), "Brissac".into()];
        for trip in 0..2 {
            let turn = pick(3);
            let word = pick(8);
            let new = WORDS[pick(WORDS.len())];
            let kind = pick(3);
            let (next, carried) = corrected(&mut case, &draft, &actions, &answers, |turns| {
                let at = turn % turns.len();
                let mut said: Vec<String> = turns[at]
                    .text
                    .as_deref()
                    .unwrap_or_default()
                    .split(' ')
                    .map(str::to_owned)
                    .collect();
                let word = word % said.len();
                // A hidden word rewritten is as secret as it was.
                if kind == 0 {
                    let old = said[word].trim_end_matches('.').to_owned();
                    if secrets.contains(&old) && new.starts_with(char::is_uppercase) {
                        secrets.push(new.to_owned());
                    }
                    said[word] = new.to_owned();
                } else if kind == 1 {
                    said.insert(word, new.to_owned());
                } else if turns.len() > 1 {
                    turns.rotate_left(1);
                    return;
                }
                turns[at].text = Some(said.join(" "));
            });
            answers = carried
                .answers
                .iter()
                .map(|a| a.unwrap_or(ReviewDecision::Automatic))
                .collect();
            actions = carried.actions.clone();
            if trip == 1 {
                let copy = copy_of(&mut case, next, &carried, &format!("{round}.txt"));
                for secret in &secrets {
                    assert!(!copy.contains(secret.as_str()), "{round} {secret}: {copy}");
                }
                break;
            }
            draft = next;
        }
    }
}

#[test]
fn a_voice_name_said_to_be_a_person_is_previewed_as_the_copy_will_carry_it() {
    let mut case = Case::new();
    let draft = case.draft(
        &turns(&[Some("Nous reprenons le dossier.")]),
        &[(1, "Maman")],
    );
    let start = draft.text().find("Maman").unwrap();
    let actions = vec![NameAction::Recategorize {
        start,
        end: start + "Maman".len(),
        category: WordKind::Person,
    }];
    let review = case.store.names_review(&draft, &actions).unwrap();
    let preview = review
        .map
        .replaced
        .iter()
        .find(|value| value.original == "Maman")
        .unwrap()
        .replacement
        .clone();
    assert!(!preview.is_empty());
    let (copy, _) = case.save_under(draft, &actions, "un.txt").unwrap();
    assert!(copy.contains(&preview), "{preview}: {copy}");
}

/// "Cacher comme : Personne" on a voice name, as "Cacher", gives the fictitious
/// name of a person: the one the preview shows, the same in the next recording.
#[test]
fn a_voice_name_hidden_as_a_person_is_previewed_as_the_copy_carries_it() {
    for name in [
        "Li", "Rose", "Bo Ek", "Mme D.", "Maman", "Juge", "Kermadec", "Le Juge", "La Rose",
    ] {
        let mut case = Case::new();
        let mut fictitious = Vec::new();
        for out in ["un.anon.txt", "deux.anon.txt"] {
            let draft = case.draft(
                &turns(&[Some("Bonjour."), Some("Oui."), Some("Merci.")]),
                &[(1, name), (2, "Vorzan")],
            );
            let original = draft.text().to_owned();
            let at = original.find(name).unwrap();
            let chosen = [NameAction::HideAs {
                start: at,
                end: at + name.len(),
                category: WordKind::Person,
            }];
            let actions = asked_names(&case, &draft, &chosen);
            let review = case.store.names_review(&draft, &actions).unwrap();
            // In the next recording the name is one the dossier knows, listed
            // with the names; there the two copies are compared.
            let preview = review
                .map
                .replaced
                .iter()
                .find(|value| value.original == name)
                .map(|value| value.replacement.clone());
            let (copy, _) = case.save_under(draft, &actions, out).unwrap();
            assert!(!copy.contains(name), "{copy}");
            assert!(!copy.contains("DONNEE-PROTEGEE"), "{name}: {copy}");
            // The preview is the base writing; the copy takes the case of the
            // word, "D" being a capital.
            if out.starts_with("un") {
                let preview = preview.unwrap_or_else(|| panic!("{name}: no preview"));
                assert!(
                    copy.to_lowercase().contains(&preview.to_lowercase()),
                    "{name} {preview}: {copy}"
                );
            }
            let label = copy.split_once("] ").unwrap().1;
            fictitious.push(label.split_once(" : ").unwrap().0.to_owned());
            assert_eq!(
                case.store
                    .restore_pasted(&case.id, &copy)
                    .unwrap()
                    .plain_text,
                original
            );
        }
        assert_eq!(fictitious[0], fictitious[1], "{name}");
    }
}

/// The review says which of its questions is a name typed for a voice.
#[test]
fn the_question_about_a_voice_name_is_named_as_one() {
    let mut case = Case::new();
    let draft = case.draft(&turns(&[Some("Le Juge arrive.")]), &[(1, "Juge")]);
    let review = case.store.names_review(&draft, &[]).unwrap();
    let rows = review.standard.identifier_reviews();
    assert!(!rows.is_empty());
    let asked: Vec<(usize, usize)> = rows
        .iter()
        .map(|row| (row.span().start, row.span().end))
        .collect();
    let voices: Vec<(usize, usize)> = review.map.voices.iter().map(|v| (v.start, v.end)).collect();
    assert_eq!(voices, asked);
}

fn hide_as(draft: &TxtDraft, word: &str, category: WordKind) -> NameAction {
    let start = draft.text().find(word).unwrap();
    NameAction::HideAs {
        start,
        end: start + word.len(),
        category,
    }
}

/// The words the actions of a carried review hide as `category`.
fn hidden_as(draft: &TxtDraft, actions: &[NameAction], category: WordKind) -> Vec<String> {
    actions
        .iter()
        .filter_map(|action| match *action {
            NameAction::HideAs {
                start,
                end,
                category: said,
            } if said == category => Some(draft.text()[start..end].to_owned()),
            _ => None,
        })
        .collect()
}

/// A word hidden as a category stays so when a correction before it moves it,
/// or when it is itself corrected; removed, nothing else takes its place.
#[test]
fn a_word_hidden_as_a_category_follows_the_correction() {
    const WORD: &str = "Vauselin";
    for category in [
        WordKind::Person,
        WordKind::Place,
        WordKind::Organization,
        WordKind::Address,
    ] {
        for (from, to, now) in [
            ("Alors voici", "Alors, comme convenu, voici", Some(WORD)),
            (WORD, "Vauzelin", Some("Vauzelin")),
            (" Vauselin", "", None),
        ] {
            let mut case = Case::new();
            let draft = case.draft(
                &turns(&[Some(
                    "Alors voici le dossier Vauselin, rendez-vous avec Monsieur Vorzanek.",
                )]),
                &[],
            );
            let actions = vec![hide_as(&draft, WORD, category)];
            let (next, carried) = corrected(&mut case, &draft, &actions, &[], rewrite(from, to));
            let original = next.text().to_owned();
            let expected: Vec<String> = now.into_iter().map(str::to_owned).collect();
            assert_eq!(
                hidden_as(&next, &carried.actions, category),
                expected,
                "{category:?} {from}: {:?}",
                carried.again
            );
            assert_eq!(carried.actions.len(), expected.len());
            let copy = copy_of(&mut case, next, &carried, "un.txt");
            match now {
                Some(word) => assert!(!copy.contains(word), "{category:?}: {copy}"),
                // What stood around the removed word stays readable.
                None => assert!(
                    copy.contains("le dossier, rendez-vous avec Monsieur"),
                    "{category:?}: {copy}"
                ),
            }
            assert_eq!(
                case.store
                    .restore_pasted(&case.id, &copy)
                    .unwrap()
                    .plain_text,
                original
            );
        }
    }
}

#[test]
fn a_copy_saved_with_a_category_is_corrected_saved_again_and_both_restore() {
    let mut case = Case::new();
    let draft = case.draft(
        &turns(&[Some("Le dossier Vauselin est prêt près du pré Colvert.")]),
        &[],
    );
    let actions = vec![
        hide_as(&draft, "Vauselin", WordKind::Organization),
        hide_as(&draft, "pré Colvert", WordKind::Place),
    ];
    let spoken = draft.text().to_owned();
    let (first, record) = case.save_under(draft, &actions, "un.txt").unwrap();

    // "Corriger", then the person was not an organization after all.
    let expected = case.active();
    let (draft, ..) = case
        .store
        .reopen_review(&case.id, &expected, &record.id)
        .unwrap();
    let mut chosen = actions.clone();
    chosen[0] = hide_as(&draft, "Vauselin", WordKind::Person);
    let (next, carried) = corrected(
        &mut case,
        &draft,
        &chosen,
        &[],
        rewrite("Le dossier", "Bien, le dossier"),
    );
    assert_eq!(
        hidden_as(&next, &carried.actions, WordKind::Person),
        ["Vauselin"]
    );
    assert_eq!(
        hidden_as(&next, &carried.actions, WordKind::Place),
        ["pré Colvert"]
    );
    let text = next.text().to_owned();
    let second = copy_of(&mut case, next, &carried, "deux.txt");
    assert!(
        !second.contains("Vauselin") && !second.contains("Colvert"),
        "{second}"
    );
    for (copy, original) in [(&first, &spoken), (&second, &text)] {
        assert_eq!(
            &case
                .store
                .restore_pasted(&case.id, copy)
                .unwrap()
                .plain_text,
            original
        );
    }
}
// À ajouter à la fin de storage/exports/names_service_replay/audio.rs ; lancer avec « sonde_couverture --nocapture ».

/// Names typed for voices, in the forms people write them.
const VOICE_NAMES: [&str; 33] = [
    "Vauzelin",
    "Mme Vauzelin",
    "M. Vauzelin",
    "Monsieur Vauzelin",
    "Me Vauzelin",
    "Maître Vauzelin",
    "Dr Vauzelin",
    "Madame Odile Vauzelin",
    "Mme D.",
    "Mme de Brissac",
    "Odile de Brissac",
    "Odile Le Vauzelin",
    "Jean-Paul Vauzelin",
    "Témoin 2",
    "Vauzelin 2",
    "Mme Vauzelin (mère)",
    "Odile V.",
    "O. Vauzelin",
    "L'expert",
    "Mme la juge Vauzelin",
    "Juge Vauzelin",
    "Mme",
    "VAUZELIN Odile",
    "Mme VAUZELIN",
    "Odile et Yann",
    "D'Orbec",
    "mère de Vauzelin",
    "Expert n° 3",
    "Voix A",
    "Mme Vauzelin 2",
    "T2",
    "Témoin 2b",
    "Lot 12345",
];

const SCREEN_CASES: &str = "../../apps/desktop/src/review/voices.cases.json";

/// What the window receives of a review, and the answers a user gets by
/// default. Fictitious writings are drawn at random: positions only are kept.
fn shown_on_screen(
    case: &Case,
    draft: &TxtDraft,
    actions: &[NameAction],
) -> (serde_json::Value, Vec<ReviewDecision>) {
    let review = case.store.names_review(draft, actions).unwrap();
    let rows = review.standard.identifier_reviews();
    let answers: Vec<_> = rows
        .iter()
        .map(|item| match item.category() {
            Category::Person | Category::Organization => ReviewDecision::Mask,
            _ => ReviewDecision::Substitute,
        })
        .collect();
    let questions: Vec<_> = rows
        .iter()
        .zip(&review.plan.pending)
        .enumerate()
        .map(|(index, (row, pending))| {
            let pending = serde_json::to_value(pending).unwrap();
            serde_json::json!({
                "index": index,
                "start": row.span().start,
                "end": row.span().end,
                "category": row.category(),
                "reason": pending["reason"],
                "candidates": [],
                "canKeepInClear": true,
            })
        })
        .collect();
    let entities: Vec<_> = review
        .standard
        .entities
        .iter()
        .enumerate()
        .map(|(index, row)| {
            serde_json::json!({
                "index": index,
                "start": row.span().start,
                "end": row.span().end,
                "category": row.category(),
                "source": "rule",
            })
        })
        .collect();
    let mut names = serde_json::to_value(&review.map).unwrap();
    fixed(&mut names);
    let shown = serde_json::json!({
        "entities": entities,
        "identifierReviews": questions,
        "names": names,
    });
    (shown, answers)
}

/// And what it receives of the copy under those answers.
fn copied_on_screen(
    case: &mut Case,
    draft: &mut TxtDraft,
    actions: &[NameAction],
) -> (serde_json::Value, serde_json::Value, Vec<ReviewDecision>) {
    let (shown, answers) = shown_on_screen(case, draft, actions);
    let prepared = case
        .store
        .prepare_names_actions(draft, actions, &answers)
        .unwrap();
    let mut copy = draft.report().clone();
    std::mem::swap(draft.report_mut(), &mut copy);
    *draft.report_mut() = prepared;
    let (id, revision) = (case.id.clone(), case.active());
    let preview = case.store.preview_txt(&id, &revision, draft).unwrap();
    // One number per replacement, capitals aside, in order of appearance.
    let mut written: Vec<String> = Vec::new();
    let replacements: Vec<_> = preview
        .replacement_spans
        .iter()
        .map(|item| {
            let value = preview.text[item.output.start..item.output.end].to_lowercase();
            let at = written.iter().position(|w| *w == value);
            let at = at.unwrap_or_else(|| {
                written.push(value);
                written.len() - 1
            });
            serde_json::json!({
                "start": item.source.start,
                "end": item.source.end,
                "category": "person",
                "replacement": format!("R{at}"),
            })
        })
        .collect();
    // Left as it was, for the copy to be saved from.
    *draft.report_mut() = copy;
    (shown, replacements.into(), answers)
}

fn fixed(value: &mut serde_json::Value) {
    match value {
        serde_json::Value::Object(fields) => {
            for (key, value) in fields {
                match key.as_str() {
                    "pseudonym" | "replacement" => *value = "X".into(),
                    "revision" => *value = "r".into(),
                    _ => fixed(value),
                }
            }
        }
        serde_json::Value::Array(items) => items.iter_mut().for_each(fixed),
        _ => {}
    }
}

/// The review and the replacements the screen receives for every form of voice
/// name, kept in a file its own tests read: the two sides are checked together.
/// `PC_UPDATE_FIXTURES=1` writes the file again.
#[test]
fn what_the_screen_is_given_about_voice_names_is_up_to_date() {
    let mut lines = Vec::new();
    for name in VOICE_NAMES {
        for mode in ["hide", "person"] {
            for known in [false, true] {
                let mut case = Case::new();
                if known {
                    let first = case.draft(
                        &turns(&[Some("Bonjour Madame Vauzelin."), Some("Oui.")]),
                        &[(1, name)],
                    );
                    let actions = asked_names(&case, &first, &[]);
                    case.save_under(first, &actions, "zero.txt").unwrap();
                }
                let mut draft = case.draft(
                    &turns(&[Some("Bonjour."), Some("Oui."), Some("Merci.")]),
                    &[(1, name)],
                );
                let text = draft.text().to_owned();
                // The name as a label, after its timestamp.
                let at = text.find(&format!("] {name} :")).unwrap() + 2;
                let chosen: Vec<NameAction> = if mode == "person" {
                    vec![NameAction::HideAs {
                        start: at,
                        end: at + name.len(),
                        category: WordKind::Person,
                    }]
                } else {
                    Vec::new()
                };
                let actions = asked_names(&case, &draft, &chosen);
                let mut line = |flow: &str,
                                before: serde_json::Value,
                                after: serde_json::Value,
                                replacements: serde_json::Value,
                                text: &str| {
                    lines.push(
                        serde_json::json!({
                            "name": name, "mode": mode, "known": known, "flow": flow,
                            "text": text, "at": [at, at + name.len()],
                            "before": before, "after": after, "replacements": replacements,
                        })
                        .to_string(),
                    );
                };
                let (before, ..) = shown_on_screen(&case, &draft, &[]);
                let (after, replacements, answers) =
                    copied_on_screen(&mut case, &mut draft, &actions);
                line(
                    "first",
                    before.clone(),
                    after.clone(),
                    replacements.clone(),
                    &text,
                );
                if known {
                    continue;
                }
                // The transcript corrected, then the copy saved and corrected.
                let (mut next, carried) = corrected(
                    &mut case,
                    &draft,
                    &actions,
                    &answers,
                    rewrite("Merci.", "Merci bien."),
                );
                let edited = copied_on_screen(&mut case, &mut next, &carried.actions);
                line("edited", before.clone(), edited.0, edited.1, next.text());
                let (_, record) = case
                    .save_answered(draft, &actions, &answers, "un.txt")
                    .unwrap();
                let expected = case.active();
                let (mut again, ..) = case
                    .store
                    .reopen_review(&case.id, &expected, &record.id)
                    .unwrap_or_else(|e| panic!("REOPEN {name} {mode}: {e:?}"));
                let reopened = copied_on_screen(&mut case, &mut again, &actions);
                assert_eq!(
                    reopened.0["names"]["voices"], after["names"]["voices"],
                    "{name} {mode}: a reopened review knows its voice names"
                );
                line("reopened", before, reopened.0, reopened.1, &text);
            }
        }
    }
    kept_file(SCREEN_CASES, &lines);
}

/// Fails if `path` no longer holds these cases, one per line.
/// `PC_UPDATE_FIXTURES=1` writes it again.
fn kept_file(path: &str, lines: &[String]) {
    let written = format!("[\n{}\n]\n", lines.join(",\n"));
    if std::env::var_os("PC_UPDATE_FIXTURES").is_some() {
        std::fs::write(path, &written).unwrap();
    }
    let kept = std::fs::read_to_string(path).unwrap_or_default();
    assert!(
        kept.replace("\r\n", "\n") == written,
        "{path}: run again with PC_UPDATE_FIXTURES=1 and check the difference"
    );
}

/// Two hundred voice names made at random: never a refusal, never a letter of
/// the name readable, and the copy gives the transcript back.
#[test]
fn no_voice_name_is_refused_or_left_readable() {
    const TITLES: [&str; 8] = ["", "", "Mme", "M.", "Maître", "Dr", "Madame", "Me"];
    const GIVEN: [&str; 6] = ["", "Odile", "Yann", "Jean-Paul", "O.", "Zélie"];
    const PARTICLES: [&str; 6] = ["", "", "de", "Le", "d'", "Van der"];
    const FAMILY: [&str; 6] = [
        "Vauzelin",
        "Brissac",
        "Orbec",
        "Quellec-Harzo",
        "Mazelin",
        "Zorvany",
    ];
    const TAILS: [&str; 8] = ["", "", "", "2", "12", "(Zélie)", "n° 3", "4x7"];
    let mut seed = 11u64;
    let mut pick = move |below: usize| {
        seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
        (seed >> 33) as usize % below
    };
    for round in 0..200 {
        let title = TITLES[pick(8)];
        let given = GIVEN[pick(6)];
        let particle = PARTICLES[pick(6)];
        let family = FAMILY[pick(6)];
        let family = if pick(4) == 0 {
            family.to_uppercase()
        } else {
            family.to_owned()
        };
        let tail = TAILS[pick(8)];
        let glued = particle.ends_with('\'');
        let name = [title, given, particle]
            .iter()
            .filter(|part| !part.is_empty())
            .map(|part| (*part).to_owned())
            .chain([family.clone()])
            .collect::<Vec<_>>()
            .join(" ");
        let mut name = if glued {
            name.replace("d' ", "d'")
        } else {
            name
        };
        if !tail.is_empty() {
            name = format!("{name} {tail}");
        }
        let person = round % 2 == 1;
        let mut case = Case::new();
        let mut draft = case.draft(
            &turns(&[Some("Bonjour."), Some("Oui."), Some("Merci.")]),
            &[(1, &name)],
        );
        let text = draft.text().to_owned();
        let at = text.find(&format!("] {name} :")).unwrap() + 2;
        let chosen: Vec<NameAction> = if person {
            vec![NameAction::HideAs {
                start: at,
                end: at + name.len(),
                category: WordKind::Person,
            }]
        } else {
            Vec::new()
        };
        let actions = asked_names(&case, &draft, &chosen);
        let review = case.store.names_review(&draft, &actions).unwrap();
        let (_, replacements, answers) = copied_on_screen(&mut case, &mut draft, &actions);
        for voice in &review.map.voices {
            for (offset, c) in text[voice.start..voice.end].char_indices() {
                let position = voice.start + offset;
                let replaced = replacements.as_array().unwrap().iter().any(|item| {
                    item["start"].as_u64().unwrap() <= position as u64
                        && (position as u64) < item["end"].as_u64().unwrap()
                });
                let kept = voice
                    .stays
                    .iter()
                    .any(|s| s.start <= position && position < s.end);
                assert!(
                    !c.is_alphanumeric() || replaced || kept,
                    "{name}: {c} at {position}"
                );
            }
        }
        let (copy, _) = case
            .save_answered(draft, &actions, &answers, "un.txt")
            .unwrap_or_else(|e| panic!("{name} {person}: {e:?}"));
        for secret in [family.as_str(), "4x7"] {
            assert!(
                !name.contains(secret) || !copy.contains(secret),
                "{name}: {copy}"
            );
        }
        assert_eq!(
            case.store
                .restore_pasted(&case.id, &copy)
                .unwrap()
                .plain_text,
            text,
            "{name}"
        );
    }
}

const SAME_WORD_CASES: &str = "../../apps/desktop/src/review/same-word.cases.json";

/// A trade written wrong in one place and right in the others.
fn trade() -> Vec<Turn> {
    turns(&[
        Some("Il travaille dans l'apicolture depuis dix ans."),
        Some("L'apiculture, c'est son métier."),
        Some("Oui, apiculture et vente. Apiculture surtout."),
        Some("Une apiculture propre, des apicultures."),
    ])
}

fn put_right() -> impl FnOnce(&mut Vec<Turn>) {
    rewrite("apicolture", "apiculture")
}

/// Hides the first writing of `word` as `how` says.
fn hide_how(draft: &TxtDraft, word: &str, how: &str) -> NameAction {
    let category = match how {
        "person" => WordKind::Person,
        "place" => WordKind::Place,
        "organization" => WordKind::Organization,
        "address" => WordKind::Address,
        _ => return hide(draft, word),
    };
    hide_as(draft, word, category)
}

/// Every writing of the word, its plural aside, takes one replacement, capitals
/// aside; a neutral label alone tells capitals apart, as in any document.
fn one_replacement(text: &str, replacements: &serde_json::Value, how: &str) {
    let lower = text.to_ascii_lowercase();
    let mut taken = std::collections::BTreeSet::new();
    for (at, _) in lower.match_indices("apiculture") {
        if lower[at + "apiculture".len()..].starts_with('s') {
            continue;
        }
        let found = replacements.as_array().unwrap().iter().find(|item| {
            item["start"].as_u64().unwrap() <= at as u64
                && (at as u64) < item["end"].as_u64().unwrap()
        });
        let found = found.unwrap_or_else(|| panic!("{how}: left at {at}"));
        // "Autre" gives each capitalization its own, so that each comes back.
        let writing = if how == "other" {
            &text[at..at + "apiculture".len()]
        } else {
            ""
        };
        taken.insert((writing, found["replacement"].as_str().unwrap().to_owned()));
    }
    let writings: std::collections::BTreeSet<_> = taken.iter().map(|t| t.0).collect();
    assert_eq!(taken.len(), writings.len(), "{how}: {taken:?}");
}

/// Hidden before or after it is corrected, or on a copy opened again, the word
/// has one replacement, and the copy gives the transcript back. What the screen
/// receives is kept in a file its own tests read.
#[test]
fn a_corrected_word_takes_the_replacement_of_its_other_writings() {
    let mut lines = Vec::new();
    for how in ["other", "person", "place", "organization", "address"] {
        for flow in ["corrected-then-hidden", "hidden-then-corrected", "reopened"] {
            let mut case = Case::new();
            let draft = case.draft(&trade(), &[]);
            let both = || {
                vec![
                    hide_how(&draft, "apicolture", how),
                    hide_how(&draft, "apiculture", how),
                ]
            };
            let (mut next, actions, answers) = match flow {
                "corrected-then-hidden" => {
                    let (next, _) = corrected(&mut case, &draft, &[], &[], put_right());
                    let actions = vec![hide_how(&next, "apiculture", how)];
                    (next, actions, Vec::new())
                }
                "hidden-then-corrected" => {
                    let actions = both();
                    let (next, carried) = corrected(&mut case, &draft, &actions, &[], put_right());
                    (next, carried.actions, carried.answers)
                }
                _ => {
                    let actions = both();
                    let first = case.draft(&trade(), &[]);
                    let (_, record) = case.save_under(first, &actions, "un.txt").unwrap();
                    let expected = case.active();
                    let (again, ..) = case
                        .store
                        .reopen_review(&case.id, &expected, &record.id)
                        .unwrap();
                    let (next, carried) = corrected(&mut case, &again, &actions, &[], put_right());
                    (next, carried.actions, carried.answers)
                }
            };
            drop(answers);
            let text = next.text().to_owned();
            assert!(!text.contains("apicolture"));
            let (shown, replacements, defaults) = copied_on_screen(&mut case, &mut next, &actions);
            one_replacement(&text, &replacements, how);
            lines.push(
                serde_json::json!({
                    "how": how, "flow": flow, "text": text,
                    "after": shown, "replacements": replacements,
                })
                .to_string(),
            );
            let (copy, _) = case
                .save_answered(next, &actions, &defaults, "deux.txt")
                .unwrap();
            assert!(!copy.contains("apiculture "), "{how}: {copy}");
            assert!(!copy.contains("Apiculture "), "{how}: {copy}");
            assert_eq!(
                case.store
                    .restore_pasted(&case.id, &copy)
                    .unwrap()
                    .plain_text,
                text
            );
        }
    }
    kept_file(SAME_WORD_CASES, &lines);
}

/// Two spellings hidden as two things, made one by the correction: one category
/// for every writing, and the word is named to be looked at again.
#[test]
fn two_spellings_hidden_otherwise_and_made_one_are_said_to_be_looked_at_again() {
    for (first, second) in [
        ("place", "person"),
        ("person", "place"),
        ("organization", "other"),
        ("other", "address"),
    ] {
        let mut case = Case::new();
        let draft = case.draft(&trade(), &[]);
        let actions = vec![
            hide_how(&draft, "apicolture", first),
            hide_how(&draft, "apiculture", second),
        ];
        let (mut next, carried) = corrected(&mut case, &draft, &actions, &[], put_right());
        assert_eq!(carried.actions.len(), 1, "{first} {second}");
        assert!(
            carried.again.iter().any(|w| w == "apiculture"),
            "{first} {second}: {:?}",
            carried.again
        );
        // The choice made on the word which was right stands.
        let expected = hide_how(&next, "apiculture", second);
        let kind = |action: &NameAction| match action {
            NameAction::HideAs { category, .. } => Some(*category),
            _ => None,
        };
        assert_eq!(kind(&carried.actions[0]), kind(&expected));
        let text = next.text().to_owned();
        let (_, replacements, _) = copied_on_screen(&mut case, &mut next, &carried.actions);
        one_replacement(&text, &replacements, second);
    }
}

#[test]
fn a_saved_transcript_has_two_voices_brought_together_without_its_recording() {
    let mut case = Case::new();
    // One person heard as voices 2 and 3, named alike by the user.
    let turn = |start_ms, voice, text: &str| Turn {
        start_ms,
        voice: Some(voice),
        text: Some(text.into()),
    };
    let said = [
        turn(0, 1, "Le dossier Vauselin est prêt."),
        turn(1_000, 2, "Je passerai voir Vauselin"),
        turn(2_000, 3, "dès lundi matin."),
    ];
    let draft = case.draft(&said, &[(2, "Camille Aubrac"), (3, "camille aubrac")]);
    let actions = vec![hide(&draft, "Vauselin")];
    let spoken = draft.text().to_owned();
    let (first, record) = case.save_under(draft, &actions, "un.txt").unwrap();
    let readable = ["Vauselin", "Aubrac", "aubrac", "Camille", "camille"];
    assert!(readable.iter().all(|w| !first.contains(w)), "{first}");

    std::fs::remove_file(case.recording()).unwrap();
    let expected = case.active();
    let (draft, ..) = case
        .store
        .reopen_review(&case.id, &expected, &record.id)
        .unwrap();
    let (next, carried) = corrected(&mut case, &draft, &actions, &[], |turns| {
        let rest = turns.remove(2).text.unwrap();
        let text = turns[1].text.take().unwrap();
        turns[1].text = Some(format!("{text} {rest}"));
    });
    assert!(next.text().contains("Vauselin dès lundi matin."));
    let second = copy_of(&mut case, next, &carried, "deux.txt");
    assert!(readable.iter().all(|w| !second.contains(w)), "{second}");
    assert_eq!(second.matches("\n\n").count(), 1, "{second}");

    // The first copy still gives back its own text, to the byte.
    let restored = case.store.restore_pasted(&case.id, &first).unwrap();
    assert_eq!(restored.plain_text, spoken);
}

/// A message of the dossier as the user would approve it, every question
/// answered yes.
fn typed_message(case: &mut Case, typed: &str) -> (String, Vec<String>) {
    let mut answers: Vec<crate::MessageAnswer> = Vec::new();
    let mut asked = Vec::new();
    let message = loop {
        let message = case
            .store
            .message_text(&case.id, &case.active(), typed, &answers)
            .unwrap();
        if message.questions.is_empty() {
            break message;
        }
        for question in &message.questions {
            asked.push(question.id.clone());
            answers.push(crate::MessageAnswer {
                id: question.id.clone(),
                yes: true,
            });
        }
    };
    let mut draft = case
        .store
        .txt_inspection(&case.id, &case.active())
        .unwrap()
        .inspect_message(&message, &mut Injected(&[], None))
        .unwrap();
    let actions = case.store.message_actions(&draft, &message).unwrap();
    let actions = asked_names(case, &draft, &actions);
    let review = case.store.names_review(&draft, &actions).unwrap();
    let decisions: Vec<_> = review
        .standard
        .identifier_reviews()
        .iter()
        .map(|item| match item.category() {
            Category::Person | Category::Organization => ReviewDecision::Mask,
            _ => ReviewDecision::Substitute,
        })
        .collect();
    let prepared = case
        .store
        .prepare_names_actions(&draft, &actions, &decisions)
        .unwrap();
    *draft.report_mut() = prepared;
    let (id, revision) = (case.id.clone(), case.active());
    let out = case
        .store
        .preview_txt(&id, &revision, &mut draft)
        .unwrap()
        .text;
    case.store.commit_message(&id, &revision, &draft).unwrap();
    (out, asked)
}

/// A voice name hidden in a transcription, typed in a message, takes the same
/// replacement, and the saved transcription still restores.
#[test]
fn a_hidden_voice_name_takes_the_same_replacement_in_a_message() {
    for name in ["Kermadec", "Mme Kermadec", "Mme D.", "Témoin 2", "Bo Ek"] {
        let mut case = Case::new();
        let draft = case.draft(&turns(&[Some("Bonjour."), Some("Oui.")]), &[(1, name)]);
        let source = draft.text().to_owned();
        let actions = asked_names(&case, &draft, &[]);
        let (copy, _) = case.save_under(draft, &actions, "piece.anon.txt").unwrap();
        let label = copy
            .lines()
            .find_map(|line| line.split_once("] ")?.1.split_once(" : "))
            .unwrap()
            .0
            .to_owned();
        assert_ne!(label, name, "{copy}");
        let typed = format!("Relance {name} demain.");
        let (out, asked) = typed_message(&mut case, &typed);
        assert_eq!(out, format!("Relance {label} demain."), "{name} {asked:?}");
        let restored = |text: &str| {
            case.store
                .restore_pasted(&case.id, text)
                .unwrap()
                .plain_text
        };
        assert_eq!(restored(&out), typed, "{name}");
        assert_eq!(restored(&copy), source, "{name}");
    }
}

#[test]
fn a_message_leaves_a_saved_transcript_to_correct() {
    let mut case = Case::new();
    let said = [Some("Le dossier Vauselin est prêt, rendez-vous lundi.")];
    let draft = case.draft(&turns(&said), &[(1, "Camille Aubrac")]);
    let actions = vec![hide(&draft, "Vauselin")];
    let spoken = draft.text().to_owned();
    let (first, record) = case.save_under(draft, &actions, "un.txt").unwrap();
    typed_message(
        &mut case,
        "Écris à Camille Aubrac et Mme Tessier pour Vauselin.",
    );
    let expected = case.active();
    let (draft, ..) = case
        .store
        .reopen_review(&case.id, &expected, &record.id)
        .unwrap();
    let (next, carried) = corrected(
        &mut case,
        &draft,
        &actions,
        &[],
        rewrite("Vauselin", "Vauzelin"),
    );
    let text = next.text().to_owned();
    let copy = copy_of(&mut case, next, &carried, "nouveau.txt");
    assert!(
        !copy.contains("Vauzelin") && !copy.contains("Aubrac"),
        "{copy}"
    );
    let restored = |copy: &str| {
        case.store
            .restore_pasted(&case.id, copy)
            .unwrap()
            .plain_text
    };
    assert_eq!(restored(&copy), text);
    assert_eq!(restored(&first), spoken);
}

#[test]
fn a_hidden_word_stays_hidden_when_a_correction_capitalizes_it() {
    let mut case = Case::new();
    let said = [Some("Il parle d’apiculture."), Some("Nous verrons demain.")];
    let draft = case.draft(&turns(&said), &[]);
    let actions = vec![hide(&draft, "apiculture")];
    let (next, carried) = corrected(
        &mut case,
        &draft,
        &actions,
        &[],
        rewrite("Nous verrons", "Apiculture : nous verrons"),
    );
    let copy = copy_of(&mut case, next, &carried, "majuscule.txt");
    assert!(!copy.to_lowercase().contains("apiculture"), "{copy}");
    let restored = case
        .store
        .restore_pasted(&case.id, &copy)
        .unwrap()
        .plain_text;
    assert!(
        restored.contains("d’apiculture") && restored.contains("Apiculture :"),
        "{restored}"
    );
}

/// Two voices named as one person, brought together in the saved transcription:
/// a message citing that name takes the replacement of the copy and restores.
#[test]
fn a_person_heard_as_two_voices_takes_one_replacement_in_a_message() {
    for name in ["Kermadec", "Mme D.", "Bo Ek", "Camille Aubrac"] {
        let mut case = Case::new();
        let turn = |start_ms, voice, text: &str| Turn {
            start_ms,
            voice: Some(voice),
            text: Some(text.into()),
        };
        let said = [
            turn(0, 1, "Bonjour."),
            turn(1_000, 2, "Je passerai"),
            turn(2_000, 3, "dès lundi matin."),
        ];
        let draft = case.draft(&said, &[(2, name), (3, name)]);
        let source = draft.text().to_owned();
        let actions = asked_names(&case, &draft, &[]);
        let (first, record) = case.save_under(draft, &actions, "un.txt").unwrap();

        let expected = case.active();
        let (draft, ..) = case
            .store
            .reopen_review(&case.id, &expected, &record.id)
            .unwrap();
        let (next, carried) = corrected(&mut case, &draft, &actions, &[], |turns| {
            let rest = turns.remove(2).text.unwrap();
            let text = turns[1].text.take().unwrap();
            turns[1].text = Some(format!("{text} {rest}"));
        });
        let joined = next.text().to_owned();
        let second = copy_of(&mut case, next, &carried, "deux.txt");
        let label = |copy: &str| {
            let line = copy.lines().find(|line| line.contains("passerai")).unwrap();
            let after = line.split_once("] ").unwrap().1;
            after.split_once(" : ").unwrap().0.to_owned()
        };
        assert_ne!(label(&second), name, "{second}");
        assert_eq!(label(&first), label(&second), "{first}{second}");

        let typed = format!("Relance {name} demain.");
        let (out, asked) = typed_message(&mut case, &typed);
        assert_eq!(
            out,
            format!("Relance {} demain.", label(&second)),
            "{name} {asked:?}"
        );
        for (copy, original) in [(&out, &typed), (&second, &joined), (&first, &source)] {
            let restored = case.store.restore_pasted(&case.id, copy).unwrap();
            assert_eq!(&restored.plain_text, original, "{name}");
        }
    }
}

/// Two voices brought together in the saved transcription follow the rules of
/// any text: a hidden word under every capitalization, its plural asked.
#[test]
fn a_transcript_with_two_voices_made_one_hides_a_word_however_written_and_asks_its_plural() {
    let mut case = Case::new();
    let turn = |start_ms, voice, text: &str| Turn {
        start_ms,
        voice: Some(voice),
        text: Some(text.into()),
    };
    let said = [
        turn(0, 1, "Il parle d’apiculture."),
        turn(1_000, 2, "Apiculture, je disais,"),
        turn(2_000, 3, "comme les apicultures voisines."),
    ];
    let draft = case.draft(&said, &[(2, "Kermadec"), (3, "Kermadec")]);
    let actions = asked_names(&case, &draft, &[hide(&draft, "apiculture")]);
    let (first, record) = case.save_under(draft, &actions, "un.txt").unwrap();
    let expected = case.active();
    let (draft, ..) = case
        .store
        .reopen_review(&case.id, &expected, &record.id)
        .unwrap();
    let (next, carried) = corrected(&mut case, &draft, &actions, &[], |turns| {
        let rest = turns.remove(2).text.unwrap();
        let text = turns[1].text.take().unwrap();
        turns[1].text = Some(format!("{text} {rest}"));
    });
    let joined = next.text().to_owned();
    let review = case.store.names_review(&next, &carried.actions).unwrap();
    let asked: Vec<_> = review
        .standard
        .identifier_reviews()
        .iter()
        .map(|item| &joined[item.span().start..item.span().end])
        .filter(|written| written.to_lowercase().starts_with("apiculture"))
        .collect();
    assert_eq!(asked, ["apicultures"]);
    let second = copy_of(&mut case, next, &carried, "deux.txt");
    for copy in [&first, &second] {
        assert!(!copy.to_lowercase().contains("apiculture"), "{copy}");
    }
    let restored = case.store.restore_pasted(&case.id, &second).unwrap();
    assert_eq!(restored.plain_text, joined);
}
