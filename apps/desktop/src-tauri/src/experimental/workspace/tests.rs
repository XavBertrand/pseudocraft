mod unassignment;

use super::*;
use anonym_core::inference::{EntitySpan, InferenceEngine, InferenceError, InferenceInput};
use std::fs;

const FIRST: &str = "Contact : premier@bureau.invalid.";
const SECOND: &str = "Contact : premier@bureau.invalid. Copie : second@autre.invalid.";

struct Fixture;

impl InferenceEngine for Fixture {
    fn infer(&mut self, _: InferenceInput<'_>) -> Result<Vec<EntitySpan>, InferenceError> {
        Ok(Vec::new())
    }
}

fn open(path: &Path) -> Workspace {
    let mut workspace = Workspace {
        store: Some(Store::open_test_native(path).unwrap()),
        ..Workspace::default()
    };
    workspace.initialize(false).unwrap();
    workspace
}

fn analyze(workspace: &mut Workspace, selection: &Selection, path: &Path) -> Review {
    let inspection = workspace.import_revision(selection).unwrap();
    let revision = inspection.revision_id().to_owned();
    let draft = inspection.inspect_txt(path, &mut Fixture).unwrap();
    workspace.begin(selection, revision, draft).unwrap()
}

#[test]
fn desktop_reopens_dictionaries_reuses_mappings_and_restores_exact_history() {
    let root = tempfile::tempdir().unwrap();
    let database = root.path().join("cases.sqlite3");
    let source = root.path().join("premier.txt");
    let later = root.path().join("second.txt");
    fs::write(&source, FIRST).unwrap();
    fs::write(&later, SECOND).unwrap();

    let mut workspace = open(&database);
    let case = workspace.create("Dossier A").unwrap();
    let scope = &case.selection;
    assert_eq!(case.mapping_count, 0);
    let review = analyze(&mut workspace, scope, &source);
    assert_eq!(review.revision_id, case.case.active_revision);
    assert_eq!(review.text, FIRST);
    assert_eq!(
        workspace
            .review(scope, Some(&review.token))
            .unwrap()
            .unwrap()
            .token,
        review.token
    );
    assert!(matches!(
        workspace.delete(&scope.case_id),
        Err(Error::ReviewPending)
    ));
    assert!(matches!(
        workspace.export(scope, &review.token, root.path(), "a.txt"),
        Err(Error::ReviewPending)
    ));
    let approved = workspace
        .approve(scope, &review.token, ReviewEdits::default())
        .unwrap();
    assert_eq!(approved.filename, "premier.anon.txt");
    assert_eq!(approved.substitutions, 1);
    let canonical_source = source.canonicalize().unwrap();
    // Opening the Save As dialog (or cancelling it) does not publish or
    // change the approved operation; retry can still use the same token.
    for _ in 0..2 {
        assert_eq!(
            workspace
                .export_dialog_options(scope, &review.token, &approved.filename)
                .unwrap(),
            (canonical_source.parent().unwrap().to_path_buf(), "txt")
        );
        assert_eq!(
            workspace.snapshot(scope).unwrap().case.active_revision,
            case.case.active_revision
        );
    }
    assert!(matches!(
        workspace.export_dialog_options(scope, &review.token, "../different.anon.txt"),
        Err(Error::InvalidSelection)
    ));
    assert!(matches!(
        workspace.export_dialog_options(scope, &review.token, "different.anon.pdf"),
        Err(Error::ExportFormatMismatch)
    ));

    assert!(matches!(
        workspace.export(scope, &review.token, root.path(), "premier.txt"),
        Err(Error::OriginalDestination)
    ));
    let occupied = root.path().join("occupied.txt");
    fs::write(&occupied, b"unchanged").unwrap();
    assert!(matches!(
        workspace.export(scope, &review.token, root.path(), "occupied.txt"),
        Err(Error::DestinationOccupied)
    ));
    let other_directory = root.path().join("Autre dossier");
    fs::create_dir(&other_directory).unwrap();
    let chosen = "Transcription revue.txt";
    let exported = workspace
        .export(scope, &review.token, &other_directory, chosen)
        .unwrap();
    assert_eq!(exported.id, review.token);
    let first_output = fs::read_to_string(other_directory.join(chosen)).unwrap();
    assert!(!root.path().join(&approved.filename).exists());
    assert_eq!(first_output, approved.text);
    assert_eq!(fs::read_to_string(&source).unwrap(), FIRST);
    assert_eq!(fs::read(&occupied).unwrap(), b"unchanged");
    assert!(matches!(
        workspace.export(scope, &review.token, root.path(), "duplicate.txt"),
        Err(Error::ReviewExpired)
    ));
    drop(workspace);

    let mut workspace = open(&database);
    let case = workspace
        .open(Some(scope.case_id.clone()))
        .unwrap()
        .unwrap();
    let scope = &case.selection;
    assert_eq!(case.mapping_count, 1);
    assert_eq!(case.documents.len(), 1);
    assert!(workspace.verify(scope, &review.token).is_ok());
    assert_eq!(
        workspace.restore(scope, &first_output).unwrap().plain_text,
        FIRST
    );
    let next = analyze(&mut workspace, scope, &later);
    let approved_next = workspace
        .approve(scope, &next.token, ReviewEdits::default())
        .unwrap();
    assert!(approved_next.text.starts_with(&first_output));
    workspace
        .export(scope, &next.token, root.path(), &approved_next.filename)
        .unwrap();
    assert_eq!(workspace.snapshot(scope).unwrap().documents.len(), 2);
    // The earlier copy is still recognized once the dossier has moved on.
    assert_eq!(
        workspace.restore(scope, &first_output).unwrap().plain_text,
        FIRST
    );
    let renamed = workspace.rename(scope, "A — archivé").unwrap();
    assert_eq!(renamed.details.name, "A — archivé");

    let other = workspace.create("Dossier B").unwrap();
    assert_eq!(other.mapping_count, 0);
    // Another dossier never gives its names.
    let elsewhere = workspace.restore(&other.selection, &first_output).unwrap();
    assert_eq!(elsewhere.restored_count, 0);
    assert!(matches!(
        workspace.restore(scope, &first_output),
        Err(Error::StaleSelection)
    ));
    workspace.delete(&other.case.id).unwrap();
    let cases = workspace.initialize(false).unwrap().cases;
    assert_eq!(cases.len(), 1);
    assert_eq!(cases[0].details.name, "A — archivé");
}

#[test]
fn stale_case_selection_revision_and_source_invalidate_review() {
    let root = tempfile::tempdir().unwrap();
    let database = root.path().join("cases.sqlite3");
    let source = root.path().join("source.txt");
    let competing_source = root.path().join("competing.txt");
    fs::write(&source, FIRST).unwrap();
    fs::write(&competing_source, SECOND).unwrap();
    let mut workspace = open(&database);
    let first = workspace.create("A").unwrap();
    let second = workspace.create("B").unwrap();

    let old = workspace
        .store()
        .unwrap()
        .txt_inspection(&first.case.id, &first.case.active_revision)
        .unwrap()
        .inspect_txt(&source, &mut Fixture)
        .unwrap();
    assert!(matches!(
        workspace.begin(&first.selection, first.case.active_revision, old),
        Err(Error::StaleSelection)
    ));
    let review = analyze(&mut workspace, &second.selection, &source);
    let first = workspace.open(Some(first.case.id)).unwrap().unwrap();
    assert!(matches!(
        workspace.approve(&second.selection, &review.token, ReviewEdits::default()),
        Err(Error::StaleSelection)
    ));
    let scope = &first.selection;
    let review = analyze(&mut workspace, scope, &source);
    workspace
        .approve(scope, &review.token, ReviewEdits::default())
        .unwrap();

    let mut competing = Store::open_test_native(&database).unwrap();
    competing
        .export_txt(
            &scope.case_id,
            &review.revision_id,
            competing
                .txt_inspection(&scope.case_id, &review.revision_id)
                .unwrap()
                .inspect_txt(&competing_source, &mut Fixture)
                .unwrap(),
            &root.path().join("competing.anon.txt"),
        )
        .unwrap();
    assert!(matches!(
        workspace.export(scope, &review.token, root.path(), "stale.txt"),
        Err(Error::StaleRevision)
    ));
    assert!(!root.path().join("stale.txt").exists());
    assert_eq!(workspace.snapshot(scope).unwrap().documents.len(), 1);

    let review = analyze(&mut workspace, scope, &source);
    fs::write(&source, SECOND).unwrap();
    assert!(matches!(
        workspace.approve(scope, &review.token, ReviewEdits::default()),
        Err(Error::SourceChanged)
    ));
    assert!(workspace.review(scope, None).unwrap().is_none());
}

#[test]
#[ignore = "requires an assembled experimental assets directory"]
fn pinned_model_detects_and_exports_with_durable_review() {
    let assets = PathBuf::from(std::env::var_os("PSEUDOCRAFT_ASSETS_TEST").unwrap());
    let mut model = super::super::load_model(&assets, &assets).unwrap();
    let root = tempfile::tempdir().unwrap();
    let mut workspace = open(&root.path().join("cases.sqlite3"));
    let scope = workspace.create("Dossier GLiNER").unwrap().selection;
    let input =
        "Mme Élise d’Aubrecourt a écrit à Mme Zoé Vandel.\r\nContact : test@bureau.invalid.";
    let original = root.path().join("synthétique.txt");
    fs::write(&original, input).unwrap();
    let inspection = workspace.import_revision(&scope).unwrap();
    let revision = inspection.revision_id().to_owned();
    let draft = inspection.inspect_txt(&original, &mut model).unwrap();
    let review = workspace.begin(&scope, revision, draft).unwrap();
    assert!(
        review
            .entities
            .iter()
            .any(|entity| entity.source == DetectionSource::Model)
    );
    let approved = workspace
        .approve(&scope, &review.token, ReviewEdits::default())
        .unwrap();
    workspace
        .export(&scope, &review.token, root.path(), &approved.filename)
        .unwrap();
    let output = fs::read_to_string(root.path().join(&approved.filename)).unwrap();
    assert_eq!(output, approved.text);
    assert!(!output.contains("test@bureau.invalid"));
    assert_eq!(
        workspace.restore(&scope, &output).unwrap().plain_text,
        input
    );
    assert_eq!(fs::read_to_string(original).unwrap(), input);
}

#[test]
fn desktop_reopens_case_and_inspects_alias_only_txt_against_its_revision() {
    struct Person;
    impl InferenceEngine for Person {
        fn infer(&mut self, input: InferenceInput<'_>) -> Result<Vec<EntitySpan>, InferenceError> {
            let name = "Lina Brumelle";
            Ok(input
                .text
                .find(name)
                .map(|start| EntitySpan {
                    start,
                    end: start + name.len(),
                    label: "person".into(),
                    score: 0.99,
                })
                .into_iter()
                .collect())
        }
    }

    let root = tempfile::tempdir().unwrap();
    let database = root.path().join("cases.sqlite3");
    let source_a = root.path().join("personne.txt");
    let source_b = root.path().join("alias.txt");
    let a = "Mme Lina Brumelle confirme.\r\n";
    let b = "Mme Brumelle a répondu.\r\n";
    fs::write(&source_a, a).unwrap();
    fs::write(&source_b, b).unwrap();
    let mut workspace = open(&database);
    let case = workspace.create("Dossier d’alias").unwrap();
    let scope = &case.selection;
    let inspection = workspace.import_revision(scope).unwrap();
    let revision = inspection.revision_id().to_owned();
    let draft = inspection.inspect_txt(&source_a, &mut Person).unwrap();
    let review_a = workspace.begin(scope, revision, draft).unwrap();
    let approved_a = workspace
        .approve(scope, &review_a.token, ReviewEdits::default())
        .unwrap();
    workspace
        .export(scope, &review_a.token, root.path(), &approved_a.filename)
        .unwrap();
    drop(workspace);

    let mut workspace = open(&database);
    let case = workspace
        .open(Some(scope.case_id.clone()))
        .unwrap()
        .unwrap();
    let scope = &case.selection;
    let review_b = analyze(&mut workspace, scope, &source_b);
    assert_eq!(review_b.entities.len(), 1);
    assert_eq!(review_b.entities[0].source, DetectionSource::Propagation);
    let approved_b = workspace
        .approve(scope, &review_b.token, ReviewEdits::default())
        .unwrap();
    workspace
        .export(scope, &review_b.token, root.path(), &approved_b.filename)
        .unwrap();
    for (approved, source) in [(approved_a, a), (approved_b, b)] {
        let artifact = fs::read_to_string(root.path().join(approved.filename)).unwrap();
        assert_eq!(artifact, approved.text);
        assert_eq!(
            workspace
                .restore(scope, &artifact)
                .unwrap()
                .plain_text
                .as_bytes(),
            source.as_bytes()
        );
    }
}

#[test]
#[ignore = "requires an assembled experimental assets directory"]
fn m4f_pinned_documents_follow_the_desktop_review_export_and_restore_contract() {
    const A: &str = include_str!("../../../../../../tests/fixtures/m4e/document_A.txt");
    const B: &str = include_str!("../../../../../../tests/fixtures/m4e/document_B.txt");
    let assets = PathBuf::from(std::env::var_os("PSEUDOCRAFT_ASSETS_TEST").unwrap());
    let mut model = super::super::load_model(&assets, &assets).unwrap();
    let root = tempfile::tempdir().unwrap();
    let db = root.path().join("m4f.sqlite3");
    let mut workspace = open(&db);
    let mut scope = workspace.create("Dossier M4F").unwrap().selection;
    let mut artifacts = Vec::new();

    for (index, input) in [A, B].into_iter().enumerate() {
        let path = root.path().join(format!("document-{index}.txt"));
        fs::write(&path, input).unwrap();
        let inspection = workspace.import_revision(&scope).unwrap();
        let revision = inspection.revision_id().to_owned();
        let draft = inspection.inspect_txt(&path, &mut model).unwrap();
        let review = workspace.begin(&scope, revision, draft).unwrap();
        assert!(!review.identifier_reviews.is_empty());
        assert!(matches!(
            workspace.approve(&scope, &review.token, ReviewEdits::default()),
            Err(Error::IdentifierReviewRequired)
        ));
        let view = serde_json::to_value(&review).unwrap();
        let pending = view["identifierReviews"].as_array().unwrap();
        assert!(
            pending
                .iter()
                .any(|item| item["reason"] == "identity_conflict")
        );
        let mut reused = false;
        let decisions: Vec<_> = review
            .identifier_reviews
            .iter()
            .map(|item| {
                let category = item.entity.category;
                if !matches!(category, Category::Person | Category::Organization) {
                    return ReviewDecision::Substitute;
                }
                let surface = &review.text[item.entity.start..item.entity.end];
                let preferred = match surface {
                    "Émilie" => Some("Moreau-Dupont"),
                    "Fontaine" | "Amélie" => Some("Fontaine"),
                    "Petit" | "Thomas" => Some("Thomas Petit"),
                    "Marchand" => Some("Hélène Marchand"),
                    "Caroline" => Some("Saint-Clair"),
                    "Sophie" => Some("Le Gall"),
                    _ => None,
                };
                let candidate = item.pending.candidates.iter().position(|candidate| {
                    preferred.is_some_and(|expected| candidate.original.contains(expected))
                        && (index == 0 || candidate.saved)
                });
                match candidate {
                    Some(candidate) => {
                        reused = true;
                        ReviewDecision::Link { candidate }
                    }
                    None => ReviewDecision::Separate,
                }
            })
            .collect();
        assert!(reused);
        let decide = || ReviewEdits {
            decisions: decisions.clone(),
            ..ReviewEdits::default()
        };
        let approved = workspace.approve(&scope, &review.token, decide()).unwrap();
        workspace.resume_review(&scope, &review.token).unwrap();
        assert!(matches!(
            workspace.export(&scope, &review.token, root.path(), &approved.filename),
            Err(Error::ReviewPending)
        ));
        let confirmed = workspace.approve(&scope, &review.token, decide()).unwrap();
        assert_eq!(confirmed.text, approved.text);
        workspace
            .export(&scope, &review.token, root.path(), &confirmed.filename)
            .unwrap();
        let output = fs::read_to_string(root.path().join(&confirmed.filename)).unwrap();
        assert_eq!(output, confirmed.text);
        assert_eq!(fs::read_to_string(path).unwrap(), input);
        artifacts.push((output, input));
    }

    drop(workspace);
    let mut workspace = open(&db);
    scope = workspace
        .open(Some(scope.case_id.clone()))
        .unwrap()
        .unwrap()
        .selection;
    for (output, input) in artifacts {
        assert_eq!(
            workspace.restore(&scope, &output).unwrap().plain_text,
            input
        );
    }
}

const PRINT_CONTRACT: &[u8] = include_bytes!(
    "../../../../../../crates/anonym-service/tests/fixtures/producers/edge-untagged.pdf"
);
const TAGGED_CONTRACT: &[u8] =
    include_bytes!("../../../../../../crates/anonym-service/tests/fixtures/producers/edge.pdf");

struct ContractNames;

impl InferenceEngine for ContractNames {
    fn infer(&mut self, input: InferenceInput<'_>) -> Result<Vec<EntitySpan>, InferenceError> {
        Ok(["Éloïse Brumelle", "Lise Brumelle"]
            .into_iter()
            .flat_map(|surface| {
                input
                    .text
                    .match_indices(surface)
                    .map(move |(start, _)| EntitySpan {
                        start,
                        end: start + surface.len(),
                        label: "person".into(),
                        score: 0.99,
                    })
            })
            .collect())
    }
}

fn import_document(
    workspace: &mut Workspace,
    selection: &Selection,
    path: &Path,
    detector: &mut dyn InferenceEngine,
) -> Result<Review, Error> {
    let inspection = workspace.import_revision(selection)?;
    let revision = inspection.revision_id().to_owned();
    let draft = inspection.inspect_document(path, detector)?;
    workspace.begin(selection, revision, draft)
}

fn link_brumelle(review: &Review) -> ReviewEdits {
    assert!(!review.identifier_reviews.is_empty());
    let decisions = review
        .identifier_reviews
        .iter()
        .map(|item| {
            let candidate = item
                .pending
                .candidates
                .iter()
                .position(|candidate| {
                    candidate.compatible && candidate.original == "Éloïse Brumelle"
                })
                .unwrap();
            ReviewDecision::Link { candidate }
        })
        .collect();
    ReviewEdits {
        decisions,
        ..ReviewEdits::default()
    }
}

#[test]
fn desktop_pdf_review_export_and_related_txt_restore_after_reopen() {
    let root = tempfile::tempdir().unwrap();
    let database = root.path().join("cases.sqlite3");
    let source = root.path().join("Contrat.PDF");
    let related = root.path().join("Annexe.txt");
    let related_text = "Mme Brumelle confirme.\r\n";
    fs::write(&source, PRINT_CONTRACT).unwrap();
    fs::write(&related, related_text).unwrap();
    let mut workspace = open(&database);
    let case = workspace.create("Contrat fictif").unwrap();
    let scope = &case.selection;
    let review = import_document(&mut workspace, scope, &source, &mut ContractNames).unwrap();
    assert_eq!(review.format, "pdf");
    let pages = review.page_starts.as_ref().unwrap();
    assert_eq!(pages.len(), 2);
    assert!(review.text.is_char_boundary(pages[1]));
    assert!(review.text[pages[1]..].starts_with("Cabinet fictif — Annexe"));
    assert!(matches!(
        workspace.approve(scope, &review.token, ReviewEdits::default()),
        Err(Error::IdentifierReviewRequired)
    ));
    let approved = workspace
        .approve(scope, &review.token, link_brumelle(&review))
        .unwrap();
    assert_eq!(approved.filename, "Contrat.anon.txt");
    let directory = workspace.export_directory(scope, &review.token).unwrap();
    assert_eq!(directory, root.path().canonicalize().unwrap());
    let occupied = directory.join("occupied.txt");
    fs::write(&occupied, b"unchanged").unwrap();
    assert!(matches!(
        workspace.export(scope, &review.token, &directory, "occupied.txt"),
        Err(Error::DestinationOccupied)
    ));
    assert_eq!(fs::read(&occupied).unwrap(), b"unchanged");
    let item = workspace
        .export(scope, &review.token, &directory, &approved.filename)
        .unwrap();
    let details = item.details.unwrap();
    assert_eq!(details.format, "pdf");
    assert_eq!(fs::read(&source).unwrap(), PRINT_CONTRACT);
    let output = fs::read_to_string(directory.join(&approved.filename)).unwrap();
    assert_eq!(output, approved.text);
    assert!(matches!(
        workspace.export(scope, &review.token, &directory, "duplicate.txt"),
        Err(Error::ReviewExpired)
    ));

    let later = import_document(&mut workspace, scope, &related, &mut ContractNames).unwrap();
    let later_preview = workspace
        .approve(scope, &later.token, link_brumelle(&later))
        .unwrap();
    workspace
        .export(scope, &later.token, &directory, &later_preview.filename)
        .unwrap();
    drop(workspace);

    let mut workspace = open(&database);
    let reopened = workspace
        .open(Some(scope.case_id.clone()))
        .unwrap()
        .unwrap();
    assert_eq!(reopened.documents.len(), 2);
    workspace.verify(&reopened.selection, &item.id).unwrap();
    let restored = workspace.restore(&reopened.selection, &output).unwrap();
    assert_eq!(restored.plain_text, review.text);
    let later_output = fs::read_to_string(directory.join(&later_preview.filename)).unwrap();
    let later_restored = workspace
        .restore(&reopened.selection, &later_output)
        .unwrap();
    assert_eq!(later_restored.plain_text, related_text);
    let alias = |result: DeanonymizeResult| {
        result
            .segments
            .into_iter()
            .find(|segment| segment.text == "Brumelle")
            .unwrap()
            .original_pseudonym
            .unwrap()
    };
    assert_eq!(alias(restored), alias(later_restored));
    assert_eq!(fs::read(&source).unwrap(), PRINT_CONTRACT);
}

#[test]
fn desktop_refuses_unqualified_pdfs_and_rechecks_the_source_at_export() {
    let root = tempfile::tempdir().unwrap();
    let mut workspace = open(&root.path().join("cases.sqlite3"));
    let scope = workspace.create("Refus PDF").unwrap().selection;
    let source = root.path().join("Contrat.pdf");
    fs::write(&source, TAGGED_CONTRACT).unwrap();
    assert!(matches!(
        import_document(&mut workspace, &scope, &source, &mut ContractNames),
        Err(Error::PdfUnsupported)
    ));
    assert!(workspace.review(&scope, None).unwrap().is_none());
    fs::write(&source, PRINT_CONTRACT).unwrap();
    let review = import_document(&mut workspace, &scope, &source, &mut ContractNames).unwrap();
    let approved = workspace
        .approve(&scope, &review.token, link_brumelle(&review))
        .unwrap();
    let mut changed = PRINT_CONTRACT.to_vec();
    changed.push(b' ');
    fs::write(&source, &changed).unwrap();
    assert!(matches!(
        workspace.export(&scope, &review.token, root.path(), &approved.filename),
        Err(Error::SourceChanged)
    ));
    assert!(workspace.review(&scope, None).unwrap().is_none());
    assert!(workspace.snapshot(&scope).unwrap().documents.is_empty());
    assert!(!root.path().join(&approved.filename).exists());
    assert_eq!(fs::read(&source).unwrap(), changed);
}

#[test]
#[ignore = "requires an assembled experimental assets directory"]
fn pinned_model_runs_on_a_producer_pdf_and_restores_the_projection() {
    let assets = PathBuf::from(std::env::var_os("PSEUDOCRAFT_ASSETS_TEST").unwrap());
    let mut model = super::super::load_model(&assets, &assets).unwrap();
    let root = tempfile::tempdir().unwrap();
    let source = root.path().join("Contrat.pdf");
    fs::write(&source, PRINT_CONTRACT).unwrap();
    let mut workspace = open(&root.path().join("cases.sqlite3"));
    let scope = workspace.create("Contrat GLiNER").unwrap().selection;
    let review = import_document(&mut workspace, &scope, &source, &mut model).unwrap();
    assert!(
        review
            .entities
            .iter()
            .any(|entity| entity.source == DetectionSource::Model)
    );
    let decisions = review
        .identifier_reviews
        .iter()
        .map(|item| match item.pending.reason {
            anonym_core::txt::ReviewReason::Identifier => ReviewDecision::Substitute,
            _ => item
                .pending
                .candidates
                .iter()
                .position(|candidate| candidate.compatible)
                .map_or(ReviewDecision::Separate, |candidate| ReviewDecision::Link {
                    candidate,
                }),
        })
        .collect();
    let approved = workspace
        .approve(
            &scope,
            &review.token,
            ReviewEdits {
                decisions,
                ..ReviewEdits::default()
            },
        )
        .unwrap();
    workspace
        .export(&scope, &review.token, root.path(), &approved.filename)
        .unwrap();
    assert_eq!(
        workspace
            .restore(&scope, &approved.text)
            .unwrap()
            .plain_text,
        review.text
    );
}

#[test]
fn desktop_pdf_review_identifies_the_wrapped_table_page() {
    let source_bytes = include_bytes!(
        "../../../../../../crates/anonym-service/tests/fixtures/producers/writer-docx.pdf"
    );
    let root = tempfile::tempdir().unwrap();
    let source = root.path().join("Contrat-tableau.pdf");
    fs::write(&source, source_bytes).unwrap();
    let mut workspace = open(&root.path().join("cases.sqlite3"));
    let case = workspace.create("Contrat fictif").unwrap();
    let review =
        import_document(&mut workspace, &case.selection, &source, &mut ContractNames).unwrap();
    assert_eq!(review.wrapped_table_pages, vec![2]);
    assert!(
        review
            .text
            .contains("Pièce\tObjet\tMontant\n1\tAffiche créée\t250 €")
    );
}

#[test]
fn desktop_mapping_edits_publish_a_new_revision_without_rewriting_history() {
    struct People;
    impl InferenceEngine for People {
        fn infer(&mut self, input: InferenceInput<'_>) -> Result<Vec<EntitySpan>, InferenceError> {
            Ok(["Alice Monval", "Marc Bruneval"]
                .into_iter()
                .filter_map(|name| {
                    input.text.find(name).map(|start| EntitySpan {
                        start,
                        end: start + name.len(),
                        label: "person".into(),
                        score: 0.99,
                    })
                })
                .collect())
        }
    }
    let root = tempfile::tempdir().unwrap();
    let database = root.path().join("cases.sqlite3");
    let source_file = root.path().join("Convention.txt");
    let source = "Alice Monval signe. Marc Bruneval répond.";
    fs::write(&source_file, source).unwrap();
    let mut workspace = open(&database);
    let case = workspace.create("Convention fictive").unwrap();
    let scope = &case.selection;
    let inspect = |workspace: &mut Workspace| {
        let inspection = workspace.import_revision(scope).unwrap();
        let revision = inspection.revision_id().to_owned();
        let draft = inspection.inspect_txt(&source_file, &mut People).unwrap();
        workspace.begin(scope, revision, draft).unwrap()
    };
    let before = inspect(&mut workspace);
    workspace
        .approve(scope, &before.token, ReviewEdits::default())
        .unwrap();
    workspace
        .export(scope, &before.token, root.path(), "avant.txt")
        .unwrap();
    let after = inspect(&mut workspace);
    let edit = |item: &ReviewEntity| ByteSpan {
        start: item.start,
        end: item.end,
    };
    let anchor = edit(&after.entities[0]);
    let target = anonym_core::txt::MappingTarget::Replacement {
        anchor,
        generation: 1,
        alias: Some("Thaïs Rivecourt".into()),
    };
    let edits = ReviewEdits {
        mapping: after
            .entities
            .iter()
            .map(|item| MappingEdit {
                span: edit(item),
                target: target.clone(),
            })
            .collect(),
        ..ReviewEdits::default()
    };
    workspace.approve(scope, &after.token, edits).unwrap();
    workspace
        .export(scope, &after.token, root.path(), "apres.txt")
        .unwrap();
    let original_output = fs::read_to_string(root.path().join("avant.txt")).unwrap();
    let revised_output = fs::read_to_string(root.path().join("apres.txt")).unwrap();
    assert_ne!(original_output, revised_output);
    assert!(revised_output.contains("Thaïs Rivecourt"));
    drop(workspace);
    let mut workspace = open(&database);
    let reopened = workspace
        .open(Some(scope.case_id.clone()))
        .unwrap()
        .unwrap();
    for output in [original_output, revised_output] {
        let restored = workspace.restore(&reopened.selection, &output).unwrap();
        assert_eq!(restored.plain_text, source);
    }
}

#[test]
fn historical_mapping_edit_starts_a_new_native_operation_and_keeps_both_revisions() {
    use anonym_core::txt::MappingTarget;
    let root = tempfile::tempdir().unwrap();
    let database = root.path().join("cases.db");
    let source = root.path().join("source.txt");
    let original = "Contact : premier@bureau.invalid. Marianne Vervain signe.";
    fs::write(&source, original).unwrap();
    let start = original.find("Marianne").unwrap();
    let end = start + "Marianne Vervain".len();
    let edits = |alias: &str, generation| ReviewEdits {
        added: vec![ManualSpan {
            start,
            end,
            category: Category::Person,
            separate: false,
        }],
        mapping: vec![MappingEdit {
            span: ByteSpan { start, end },
            target: MappingTarget::Replacement {
                anchor: ByteSpan { start, end },
                generation,
                alias: Some(alias.into()),
            },
        }],
        ..ReviewEdits::default()
    };

    let mut workspace = open(&database);
    let case = workspace.create("Contrat fictif").unwrap();
    let review = analyze(&mut workspace, &case.selection, &source);
    workspace
        .approve(&case.selection, &review.token, edits("Nathalie Corran", 1))
        .unwrap();
    let first = workspace
        .export(&case.selection, &review.token, root.path(), "ancien.txt")
        .unwrap();
    let first_revision = first.details.unwrap().revision_id;
    let first_bytes = fs::read_to_string(root.path().join("ancien.txt")).unwrap();
    assert!(first_bytes.contains("Nathalie Corran"));
    drop(workspace);

    let mut workspace = open(&database);
    let view = workspace.open(Some(case.case.id)).unwrap().unwrap();
    assert!(
        view.documents[0]
            .details
            .as_ref()
            .unwrap()
            .can_edit_mappings
    );
    let reopened = workspace
        .reopen_mappings(&view.selection, &first.id)
        .unwrap();
    assert_ne!(reopened.token, first.id);
    assert_eq!(reopened.text, original);
    let state = reopened.historical_edits.unwrap();
    assert_eq!(state.added[0].start, start);
    assert!(
        matches!(&state.mapping[0].target, MappingTarget::Replacement { alias: Some(alias), .. }
        if alias == "Nathalie Corran")
    );
    let unchanged = workspace
        .approve(
            &view.selection,
            &reopened.token,
            edits("Nathalie Corran", 1),
        )
        .unwrap();
    assert_eq!(unchanged.text, first_bytes);
    workspace
        .resume_review(&view.selection, &reopened.token)
        .unwrap();
    workspace
        .approve(
            &view.selection,
            &reopened.token,
            edits("Estelle Somerin", 2),
        )
        .unwrap();
    assert!(matches!(
        workspace.export(&view.selection, &reopened.token, root.path(), "ancien.txt"),
        Err(Error::DestinationOccupied)
    ));
    let second = workspace
        .export(&view.selection, &reopened.token, root.path(), "nouveau.txt")
        .unwrap();
    let second_revision = second.details.unwrap().revision_id;
    assert_ne!(first_revision, second_revision);
    assert_eq!(
        fs::read_to_string(root.path().join("ancien.txt")).unwrap(),
        first_bytes
    );
    let second_bytes = fs::read_to_string(root.path().join("nouveau.txt")).unwrap();
    assert!(second_bytes.contains("Estelle Somerin"));
    for output in [first_bytes, second_bytes] {
        assert_eq!(
            workspace
                .restore(&view.selection, &output)
                .unwrap()
                .plain_text,
            original
        );
    }
}

#[test]
fn a_manual_alias_suggested_before_export_is_the_exact_visible_replacement() {
    use anonym_core::txt::MappingTarget;
    let root = tempfile::tempdir().unwrap();
    let database = root.path().join("cases.db");
    let source = root.path().join("source.txt");
    let original = "📎 GABARIT";
    fs::write(&source, original).unwrap();
    let mut workspace = open(&database);
    let case = workspace.create("Contrat fictif").unwrap();
    let review = analyze(&mut workspace, &case.selection, &source);
    let start = original.find("GABARIT").unwrap();
    let end = original.len();
    let span = ByteSpan { start, end };
    assert!(matches!(
        workspace.suggest_mapping_alias(
            &case.selection,
            &review.token,
            ByteSpan { start: 1, end },
            Category::Person,
            &[]
        ),
        Err(Error::InvalidReview)
    ));
    let first = workspace
        .suggest_mapping_alias(&case.selection, &review.token, span, Category::Person, &[])
        .unwrap();
    let next = workspace
        .suggest_mapping_alias(
            &case.selection,
            &review.token,
            span,
            Category::Person,
            &[first.alias.clone(), first.rendered.clone()],
        )
        .unwrap();
    assert_ne!(first.rendered, next.rendered);
    assert_eq!(
        workspace
            .snapshot(&case.selection)
            .unwrap()
            .case
            .active_revision,
        case.case.active_revision
    );
    let approved = workspace
        .approve(
            &case.selection,
            &review.token,
            ReviewEdits {
                added: vec![ManualSpan {
                    start,
                    end,
                    category: Category::Person,
                    separate: false,
                }],
                mapping: vec![MappingEdit {
                    span,
                    target: MappingTarget::Replacement {
                        anchor: span,
                        generation: 1,
                        alias: Some(next.alias),
                    },
                }],
                ..ReviewEdits::default()
            },
        )
        .unwrap();
    assert_eq!(approved.text, format!("📎 {}", next.rendered));
    workspace
        .export(&case.selection, &review.token, root.path(), "nouveau.txt")
        .unwrap();
    assert_eq!(
        fs::read_to_string(root.path().join("nouveau.txt")).unwrap(),
        approved.text
    );
    assert_eq!(
        workspace
            .restore(&case.selection, &approved.text)
            .unwrap()
            .plain_text,
        original
    );
}

#[test]
fn historical_markdown_replays_explicit_links_from_pending_mentions_after_restart() {
    historical_markdown_round_trip(false);
}

#[test]
fn historical_markdown_replays_pending_recategorization_and_mapping_after_restart() {
    historical_markdown_round_trip(true);
}

fn historical_markdown_round_trip(recategorize: bool) {
    use anonym_core::txt::MappingTarget;
    use anonym_service::{OcrReviewedPage, document::OcrReviewSource};

    struct Names;
    impl InferenceEngine for Names {
        fn infer(&mut self, input: InferenceInput<'_>) -> Result<Vec<EntitySpan>, InferenceError> {
            let places = input.text.find("Toulouse").map(|start| EntitySpan {
                start,
                end: start + "Toulouse".len(),
                label: "location".into(),
                score: 0.99,
            });
            Ok(["Éloïse Brumelle", "Lise Brumelle", "Porte Horizon"]
                .into_iter()
                .flat_map(|name| {
                    input
                        .text
                        .match_indices(name)
                        .map(move |(start, _)| EntitySpan {
                            start,
                            end: start + name.len(),
                            label: "person".into(),
                            score: 0.99,
                        })
                })
                .chain(places)
                .collect())
        }
    }

    let root = tempfile::tempdir().unwrap();
    let database = root.path().join("cases.db");
    let source = root.path().join("source.pdf");
    fs::write(
        &source,
        include_bytes!(
            "../../../../../../crates/anonym-service/tests/fixtures/ocr-review/signed.pdf"
        ),
    )
    .unwrap();
    let text = concat!(
        "Mme Éloïse Brumelle et Mme Lise Brumelle. ",
        "Mme Brumelle écrit. Mme Brumelle répond. Porte Horizon est une référence. GABARIT. ",
        "Lieu : Toulouse. La réunion se tient à Toulouse."
    );
    let manual_start = text.find("GABARIT").unwrap();
    let manual = ByteSpan {
        start: manual_start,
        end: manual_start + "GABARIT".len(),
    };
    let mut workspace = open(&database);
    let case = workspace.create("Contrat fictif").unwrap();
    let scope = &case.selection;
    let inspection = workspace.import_revision(scope).unwrap();
    let revision = inspection.revision_id().to_owned();
    let draft = inspection
        .inspect_ocr(
            OcrReviewSource::from_test_fixture(&source).unwrap(),
            vec![OcrReviewedPage::Transcribed(text.into())],
            &mut Names,
        )
        .unwrap();
    let review = workspace.begin(scope, revision, draft).unwrap();
    assert_eq!(review.text, text);
    assert_eq!(review.identifier_reviews.len(), 2);
    assert_eq!(
        review
            .entities
            .iter()
            .filter(|item| item.category == Category::Location)
            .count(),
        2
    );
    assert!(
        review
            .entities
            .iter()
            .any(|item| item.category == Category::Location
                && item.source == DetectionSource::Propagation)
    );

    let excluded = vec![
        review
            .entities
            .iter()
            .find(|item| &review.text[item.start..item.end] == "Porte Horizon")
            .unwrap()
            .index,
    ];
    let mut mappings = Vec::new();
    let mut decisions = Vec::new();
    for (row, desired) in review
        .identifier_reviews
        .iter()
        .zip(["Éloïse Brumelle", "Lise Brumelle"])
    {
        let candidate = row
            .pending
            .candidates
            .iter()
            .position(|candidate| candidate.original == desired)
            .unwrap();
        decisions.push(ReviewDecision::Link { candidate });
        mappings.push(MappingEdit {
            span: ByteSpan {
                start: row.entity.start,
                end: row.entity.end,
            },
            target: MappingTarget::Existing {
                group: row.pending.candidates[candidate].id,
            },
        });
    }
    if recategorize {
        let destination = review
            .entities
            .iter()
            .find(|item| &review.text[item.start..item.end] == "Toulouse")
            .unwrap()
            .proposal
            .as_ref()
            .unwrap()
            .group;
        // The review decision changes the pending category before applying
        // the explicit association to an existing identity of that category.
        decisions[0] = ReviewDecision::ReclassifyIdentity {
            category: Category::Location,
        };
        mappings[0].target = MappingTarget::Existing { group: destination };
    }
    mappings.push(MappingEdit {
        span: manual,
        target: MappingTarget::Replacement {
            anchor: manual,
            generation: 1,
            alias: Some("Nathalie Corran".into()),
        },
    });
    let before = workspace
        .approve(
            scope,
            &review.token,
            ReviewEdits {
                excluded,
                added: vec![ManualSpan {
                    start: manual.start,
                    end: manual.end,
                    category: Category::Person,
                    separate: false,
                }],
                decisions,
                mapping: mappings,
                ..ReviewEdits::default()
            },
        )
        .unwrap();
    assert!(before.text.contains("Porte Horizon"));
    assert!(before.text.contains("NATHALIE-CORRAN"));
    assert!(!before.text.contains("Brumelle"));
    assert!(!before.text.contains("Toulouse"));
    let first = workspace
        .export(scope, &review.token, root.path(), "ancien.md")
        .unwrap();
    let first_revision = first.details.unwrap().revision_id;
    let first_bytes = fs::read_to_string(root.path().join("ancien.md")).unwrap();
    assert_eq!(
        workspace.restore(scope, &first_bytes).unwrap().plain_text,
        text
    );

    // Advance the dossier independently before reopening the historical item.
    let later = root.path().join("suite.txt");
    fs::write(&later, "Contact : versant@fixture.invalid.").unwrap();
    let later = analyze(&mut workspace, scope, &later);
    workspace
        .approve(scope, &later.token, ReviewEdits::default())
        .unwrap();
    let advanced = workspace
        .export(scope, &later.token, root.path(), "suite.anon.txt")
        .unwrap()
        .details
        .unwrap()
        .revision_id;
    assert_ne!(advanced, first_revision);
    drop(workspace);

    let mut workspace = open(&database);
    let reopened_case = workspace.open(Some(case.case.id)).unwrap().unwrap();
    let reopened = workspace
        .reopen_mappings(&reopened_case.selection, &first.id)
        .unwrap();
    assert_eq!(reopened.revision_id, advanced);
    assert_eq!(reopened.text, text);
    assert_ne!(reopened.token, first.id);
    let edits = reopened.historical_edits.unwrap();
    assert_eq!(edits.excluded.len(), 1);
    assert_eq!(edits.added.len(), 1);
    assert_eq!(edits.mapping.len(), 3);
    assert!(edits.decisions.iter().all(Option::is_some));
    if recategorize {
        assert!(matches!(
            edits.decisions[0],
            Some(ReviewDecision::ReclassifyIdentity {
                category: Category::Location
            })
        ));
        assert_eq!(
            edits.mapping[0].span,
            ByteSpan {
                start: reopened.identifier_reviews[0].entity.start,
                end: reopened.identifier_reviews[0].entity.end,
            }
        );
        let destination = reopened
            .entities
            .iter()
            .find(|item| &reopened.text[item.start..item.end] == "Toulouse")
            .unwrap()
            .proposal
            .as_ref()
            .unwrap()
            .group;
        assert!(edits.mapping[0].target == MappingTarget::Existing { group: destination });
    }
    let mut edits = ReviewEdits {
        excluded: edits.excluded,
        added: edits.added,
        separated: edits.separated,
        mapping: edits.mapping,
        decisions: edits.decisions.into_iter().collect::<Option<_>>().unwrap(),
        reclassified: edits.reclassified,
        merged: edits.merged,
        canonical_labels: edits.canonical_labels,
        unassigned: vec![],
        ..ReviewEdits::default()
    };
    let unchanged = workspace
        .approve(&reopened_case.selection, &reopened.token, edits.clone())
        .unwrap();
    assert_eq!(unchanged.text, before.text);
    workspace
        .resume_review(&reopened_case.selection, &reopened.token)
        .unwrap();
    edits.mapping.last_mut().unwrap().target = MappingTarget::Replacement {
        anchor: manual,
        generation: 2,
        alias: Some("Estelle Somerin".into()),
    };
    let changed = workspace
        .approve(&reopened_case.selection, &reopened.token, edits)
        .unwrap();
    assert!(changed.text.contains("ESTELLE-SOMERIN"));
    assert!(!changed.text.contains("NATHALIE-CORRAN"));
    let second = workspace
        .export(
            &reopened_case.selection,
            &reopened.token,
            root.path(),
            "nouveau.md",
        )
        .unwrap();
    let second_revision = second.details.unwrap().revision_id;
    let second_bytes = fs::read_to_string(root.path().join("nouveau.md")).unwrap();
    assert_ne!(first_revision, second_revision);
    assert_ne!(first_bytes, second_bytes);
    assert_eq!(
        fs::read_to_string(root.path().join("ancien.md")).unwrap(),
        first_bytes
    );
    assert_eq!(
        fs::read(&source).unwrap(),
        include_bytes!(
            "../../../../../../crates/anonym-service/tests/fixtures/ocr-review/signed.pdf"
        )
    );
    let id = reopened_case.selection.case_id.clone();
    drop(workspace);
    let mut workspace = open(&database);
    let reopened_case = workspace.open(Some(id)).unwrap().unwrap();
    for output in [first_bytes, second_bytes] {
        let restored = workspace
            .restore(&reopened_case.selection, &output)
            .unwrap();
        assert_eq!(restored.plain_text, text);
    }
}

#[test]
fn legacy_export_has_no_review_but_its_exact_restoration_is_preserved() {
    let root = tempfile::tempdir().unwrap();
    let database = root.path().join("cases.db");
    let source = root.path().join("historique.txt");
    let target = root.path().join("historique.anon.txt");
    fs::write(&source, FIRST).unwrap();
    let mut workspace = open(&database);
    let case = workspace.create("Dossier fictif").unwrap();
    let scope = &case.selection;
    let inspection = workspace.import_revision(scope).unwrap();
    let revision = inspection.revision_id().to_owned();
    let draft = inspection.inspect_txt(&source, &mut Fixture).unwrap();
    // Legacy/native headless exports never generated a review snapshot.
    let record = workspace
        .write_store()
        .unwrap()
        .export_txt(&case.case.id, &revision, draft, &target)
        .unwrap();
    drop(workspace);
    let mut workspace = open(&database);
    let reopened = workspace.open(Some(case.case.id)).unwrap().unwrap();
    assert!(matches!(
        workspace.reopen_mappings(&reopened.selection, &record.id),
        Err(Error::HistoricalReviewUnavailable)
    ));
    assert!(workspace.verify(&reopened.selection, &record.id).is_ok());
    let restored = workspace
        .restore(&reopened.selection, &fs::read_to_string(&target).unwrap())
        .unwrap();
    assert_eq!(restored.plain_text, FIRST);
}

#[test]
fn preparation_localizes_incompatible_manual_replacement_and_keeps_it_protectable() {
    let root = tempfile::tempdir().unwrap();
    let mut workspace = open(&root.path().join("cases.db"));
    let source = root.path().join("synthetic.txt");
    let prefix = "Contact : premier@bureau.invalid. Préface : ";
    let value = "Formule confidentielle";
    let text = format!("{prefix}{value}.");
    fs::write(&source, &text).unwrap();
    let case = workspace.create("Dossier synthétique").unwrap();
    let scope = &case.selection;
    let review = analyze(&mut workspace, scope, &source);
    let span = ByteSpan {
        start: prefix.len(),
        end: prefix.len() + value.len(),
    };
    let mut edits = ReviewEdits {
        added: vec![ManualSpan {
            start: span.start,
            end: span.end,
            category: Category::PhoneNumber,
            separate: false,
        }],
        ..ReviewEdits::default()
    };

    let issue = workspace
        .approve_review(scope, &review.token, edits.clone(), true, None)
        .unwrap();
    assert_eq!(
        serde_json::to_value(issue).unwrap(),
        serde_json::json!({"conflict": span, "issue": "replacement"})
    );
    assert!(matches!(
        workspace.export_directory(scope, &review.token),
        Err(Error::ReviewPending)
    ));
    assert_eq!(
        workspace.snapshot(scope).unwrap().case.active_revision,
        case.case.active_revision
    );

    edits.added[0].category = Category::SensitiveData;
    let Approval::Prepared { prepared } = workspace
        .approve_review(scope, &review.token, edits, true, None)
        .unwrap()
    else {
        panic!("no prepared map after neutral protection");
    };
    assert_eq!(prepared.replacements.len(), 2);
    assert!(prepared.replacements.iter().any(|item| {
        item.span == span && item.category == Category::SensitiveData && item.replacement != value
    }));
}

#[test]
fn guarded_map_is_read_only_and_binds_the_exact_text_and_restoration() {
    let root = tempfile::tempdir().unwrap();
    let mut workspace = open(&root.path().join("cases.sqlite3"));
    let source = root.path().join("synthetic.txt");
    let text = "Contact : premier@bureau.invalid. Téléphone : 06 23 45 67 89.";
    fs::write(&source, text).unwrap();
    let case = workspace.create("Dossier synthétique").unwrap();
    let scope = &case.selection;
    let review = analyze(&mut workspace, scope, &source);
    let Approval::Prepared { prepared } = workspace
        .approve_review(scope, &review.token, ReviewEdits::default(), true, None)
        .unwrap()
    else {
        panic!("no prepared map");
    };
    assert_eq!(prepared.replacements.len(), 2);
    assert_eq!(
        workspace.snapshot(scope).unwrap().case.active_revision,
        case.case.active_revision
    );
    let Approval::Prepared {
        prepared: refreshed,
    } = workspace
        .approve_review(
            scope,
            &review.token,
            ReviewEdits::default(),
            false,
            Some(&"0".repeat(64)),
        )
        .unwrap()
    else {
        panic!("a stale map must not be approved");
    };
    assert_eq!(prepared.stamp, refreshed.stamp);
    assert!(matches!(
        workspace.export_directory(scope, &review.token),
        Err(Error::ReviewPending)
    ));
    let Approval::Approved(approved) = workspace
        .approve_review(
            scope,
            &review.token,
            ReviewEdits::default(),
            false,
            Some(&refreshed.stamp),
        )
        .unwrap()
    else {
        panic!("unchanged map was not approved");
    };
    let mut cursor = 0;
    let mut projected = String::new();
    for item in prepared.replacements {
        projected.push_str(&text[cursor..item.span.start]);
        projected.push_str(&item.replacement);
        cursor = item.span.end;
    }
    projected.push_str(&text[cursor..]);
    assert_eq!(approved.text, projected);
    workspace
        .export(scope, &review.token, root.path(), &approved.filename)
        .unwrap();
    assert_eq!(
        fs::read_to_string(root.path().join(&approved.filename)).unwrap(),
        projected
    );
    assert_eq!(
        workspace.restore(scope, &projected).unwrap().plain_text,
        text
    );
}

#[test]
fn direct_occurrence_edits_round_trip_and_reopen_without_moving_source_offsets() {
    struct PersonFixture;
    impl InferenceEngine for PersonFixture {
        fn infer(&mut self, input: InferenceInput<'_>) -> Result<Vec<EntitySpan>, InferenceError> {
            Ok(input
                .text
                .find("Roche Valmont")
                .map(|start| EntitySpan {
                    start,
                    end: start + "Roche Valmont".len(),
                    label: "person".into(),
                    score: 0.99,
                })
                .into_iter()
                .collect())
        }
    }

    let root = tempfile::tempdir().unwrap();
    let database = root.path().join("cases.db");
    let source = root.path().join("source.txt");
    let original = "Événement : Roche Valmont. Secteur : Mireval‑Clairmont. Contact : relais@preuve.invalid.\nSuite.";
    fs::write(&source, original).unwrap();
    let span = |value: &str| {
        let start = original.find(value).unwrap();
        ByteSpan {
            start,
            end: start + value.len(),
        }
    };
    let manual = |span: ByteSpan, category| ManualSpan {
        start: span.start,
        end: span.end,
        category,
        separate: false,
    };
    let label = span("Roche Valmont");
    let first = span("Mireval");
    let second = span("Clairmont");
    let complete = span("Mireval‑Clairmont");
    let critical = span("relais@preuve.invalid");

    let mut workspace = open(&database);
    let case = workspace.create("Dossier fictif").unwrap();
    let selection = &case.selection;
    let inspection = workspace.import_revision(selection).unwrap();
    let revision = inspection.revision_id().to_owned();
    let draft = inspection.inspect_txt(&source, &mut PersonFixture).unwrap();
    let review = workspace.begin(selection, revision, draft).unwrap();
    assert!(review.entities.iter().any(|item| item.start == label.start
        && item.end == label.end
        && item.category == Category::Person));
    assert!(
        review
            .entities
            .iter()
            .any(|item| item.start == critical.start
                && item.end == critical.end
                && item.category == Category::Email
                && !item.may_exclude)
    );

    let reclass = |range| ReviewEdits {
        reclassified: vec![manual(range, Category::Organization)],
        ..ReviewEdits::default()
    };
    let invalid = |workspace: &mut Workspace, edits: ReviewEdits| {
        assert!(matches!(
            workspace.approve(selection, &review.token, edits),
            Err(Error::InvalidReview)
        ))
    };
    invalid(&mut workspace, reclass(critical));
    invalid(
        &mut workspace,
        reclass(ByteSpan {
            start: label.start + 1,
            end: label.end,
        }),
    );
    invalid(
        &mut workspace,
        ReviewEdits {
            added: vec![manual(first, Category::Location)],
            merged: vec![MergedMention {
                start: first.start,
                end: critical.end,
                category: Category::Person,
                fragments: vec![first, critical],
            }],
            ..ReviewEdits::default()
        },
    );
    let across_words = span("Suite");
    invalid(
        &mut workspace,
        ReviewEdits {
            added: vec![
                manual(first, Category::Location),
                manual(across_words, Category::Person),
            ],
            merged: vec![MergedMention {
                start: first.start,
                end: across_words.end,
                category: Category::Person,
                fragments: vec![first, across_words],
            }],
            ..ReviewEdits::default()
        },
    );
    let edits = ReviewEdits {
        reclassified: vec![manual(label, Category::Organization)],
        added: vec![
            manual(first, Category::Location),
            manual(second, Category::Location),
        ],
        merged: vec![MergedMention {
            start: complete.start,
            end: complete.end,
            category: Category::Organization,
            fragments: vec![second, first],
        }],
        mapping: vec![
            MappingEdit {
                span: label,
                target: MappingTarget::Replacement {
                    anchor: label,
                    generation: 1,
                    alias: Some("Codal Cabinet".into()),
                },
            },
            MappingEdit {
                span: complete,
                target: MappingTarget::Replacement {
                    anchor: complete,
                    generation: 1,
                    alias: Some("Ardélia Conseil".into()),
                },
            },
        ],
        ..ReviewEdits::default()
    };
    let approved = workspace.approve(selection, &review.token, edits).unwrap();
    assert_eq!(approved.substitutions, 3);
    for value in [
        "Roche Valmont",
        "Mireval",
        "Clairmont",
        "relais@preuve.invalid",
    ] {
        assert!(!approved.text.contains(value));
    }
    let record = workspace
        .export(selection, &review.token, root.path(), "historique.anon.txt")
        .unwrap();
    assert_eq!(fs::read_to_string(&source).unwrap(), original);
    drop(workspace);

    let mut workspace = open(&database);
    let view = workspace.open(Some(case.case.id)).unwrap().unwrap();
    let review = workspace
        .reopen_mappings(&view.selection, &record.id)
        .unwrap();
    assert_eq!(review.text, original);
    let restored = review.historical_edits.unwrap();
    assert_eq!(restored.reclassified[0].span(), label);
    assert_eq!(restored.reclassified[0].category, Category::Organization);
    assert_eq!(restored.merged[0].fragments, vec![second, first]);
    assert_eq!(restored.mapping.len(), 2);
    let duplicate = workspace
        .approve(
            &view.selection,
            &review.token,
            ReviewEdits {
                reclassified: restored.reclassified,
                merged: restored.merged,
                added: restored.added,
                mapping: restored.mapping,
                ..ReviewEdits::default()
            },
        )
        .unwrap();
    assert_eq!(duplicate.text, approved.text);
    assert_eq!(
        workspace
            .restore(&view.selection, &approved.text)
            .unwrap()
            .plain_text,
        original
    );
}

#[test]
fn direct_merge_rejects_line_tab_and_literal_word_gaps_without_a_new_revision() {
    let long_gap = " ".repeat(33);
    for gap in ["\r\n", "\t", " si ", " 12 ", "\u{2028}", long_gap.as_str()] {
        let root = tempfile::tempdir().unwrap();
        let source = root.path().join("source.txt");
        let text = format!("Cavriel{gap}Valmeric");
        fs::write(&source, &text).unwrap();
        let mut workspace = open(&root.path().join("cases.db"));
        let case = workspace.create("Dossier fictif").unwrap();
        let review = analyze(&mut workspace, &case.selection, &source);
        assert!(review.entities.is_empty() && review.identifier_reviews.is_empty());
        let first = ByteSpan {
            start: 0,
            end: "Cavriel".len(),
        };
        let second = ByteSpan {
            start: first.end + gap.len(),
            end: text.len(),
        };
        let edits = ReviewEdits {
            added: [first, second]
                .into_iter()
                .map(|span| ManualSpan {
                    start: span.start,
                    end: span.end,
                    category: Category::Person,
                    separate: false,
                })
                .collect(),
            merged: vec![MergedMention {
                start: 0,
                end: text.len(),
                category: Category::Person,
                fragments: vec![first, second],
            }],
            ..ReviewEdits::default()
        };
        assert!(matches!(
            workspace.approve(&case.selection, &review.token, edits),
            Err(Error::InvalidReview)
        ));
        assert_eq!(
            workspace
                .snapshot(&case.selection)
                .unwrap()
                .case
                .active_revision,
            case.case.active_revision
        );
    }
}

#[test]
fn original_name_metadata_is_scope_validated_and_reopens_without_changing_the_alias() {
    let root = tempfile::tempdir().unwrap();
    let database = root.path().join("cases.sqlite3");
    let source = root.path().join("nom.txt");
    let original = "Céleste Arven conserve ce dossier.";
    let span = ByteSpan {
        start: 0,
        end: "Céleste Arven".len(),
    };
    fs::write(&source, original).unwrap();
    let mut workspace = open(&database);
    let case = workspace.create("Dossier fictif").unwrap();
    let review = analyze(&mut workspace, &case.selection, &source);
    let target = MappingTarget::New { anchor: span };
    let mut edits = ReviewEdits {
        added: vec![ManualSpan {
            start: span.start,
            end: span.end,
            category: Category::Person,
            separate: false,
        }],
        mapping: vec![MappingEdit {
            span,
            target: target.clone(),
        }],
        canonical_labels: vec![CanonicalLabel {
            target: MappingTarget::Existing { group: usize::MAX },
            label: "Référente synthétique".into(),
        }],
        ..ReviewEdits::default()
    };
    assert!(matches!(
        workspace.approve_review(&case.selection, &review.token, edits.clone(), true, None),
        Err(Error::InvalidReview)
    ));
    edits.canonical_labels[0].target = target;
    let staged = workspace
        .approve_review(&case.selection, &review.token, edits.clone(), true, None)
        .unwrap();
    let Approval::Prepared { prepared } = staged else {
        panic!("no map");
    };
    assert_eq!(prepared.replacements.len(), 1);
    let replacement = &prepared.replacements[0].replacement;
    assert_ne!(replacement, &edits.canonical_labels[0].label);
    let Approval::Approved(approved) = workspace
        .approve_review(
            &case.selection,
            &review.token,
            edits,
            false,
            Some(&prepared.stamp),
        )
        .unwrap()
    else {
        panic!("unchanged plan not approved");
    };
    let output = workspace
        .export(
            &case.selection,
            &review.token,
            root.path(),
            &approved.filename,
        )
        .unwrap();
    drop(workspace);
    let mut workspace = open(&database);
    let reopened_case = workspace.open(Some(case.case.id.clone())).unwrap().unwrap();
    let reopened = workspace
        .reopen_mappings(&reopened_case.selection, &output.id)
        .unwrap();
    let saved = reopened.historical_edits.unwrap();
    assert_eq!(saved.canonical_labels[0].label, "Référente synthétique");
    let restored = workspace
        .restore(&reopened_case.selection, &approved.text)
        .unwrap();
    assert_eq!(restored.plain_text, original);
}

#[cfg(feature = "local-llm")]
#[test]
fn advisory_scope_expires_on_approval_resume_and_cancel() {
    let root = tempfile::tempdir().unwrap();
    let source = root.path().join("source.txt");
    fs::write(&source, FIRST).unwrap();
    let mut workspace = open(&root.path().join("cases.db"));
    let case = workspace.create("Dossier fictif").unwrap();
    assert!(matches!(
        workspace.assistance_request(&case.selection, "absent"),
        Err(Error::ReviewExpired)
    ));
    let review = analyze(&mut workspace, &case.selection, &source);
    let request = workspace
        .assistance_request(&case.selection, &review.token)
        .unwrap();
    assert_eq!(request.source.as_str(), FIRST);
    assert_eq!(request.plan.pending.len(), 0);

    workspace
        .approve(&case.selection, &review.token, ReviewEdits::default())
        .unwrap();
    assert!(matches!(
        workspace.assistance_stamp(&case.selection, &review.token),
        Err(Error::ReviewExpired)
    ));
    workspace
        .resume_review(&case.selection, &review.token)
        .unwrap();
    assert_ne!(
        workspace
            .assistance_stamp(&case.selection, &review.token)
            .unwrap(),
        request.stamp
    );
    workspace.cancel(&case.selection, &review.token).unwrap();
    assert!(matches!(
        workspace.assistance_stamp(&case.selection, &review.token),
        Err(Error::ReviewExpired)
    ));
    let later = analyze(&mut workspace, &case.selection, &source);
    assert_ne!(later.token, review.token);
    assert!(matches!(
        workspace.assistance_stamp(&case.selection, &review.token),
        Err(Error::ReviewExpired)
    ));
}

#[cfg(feature = "local-llm")]
#[test]
fn advisory_snapshot_does_not_add_a_span_then_explicit_manual_add_restores() {
    let root = tempfile::tempdir().unwrap();
    let source = root.path().join("source.txt");
    let original = "📎 GABARIT";
    fs::write(&source, original).unwrap();
    let mut workspace = open(&root.path().join("cases.db"));
    let case = workspace.create("Dossier fictif").unwrap();
    let review = analyze(&mut workspace, &case.selection, &source);
    let request = workspace
        .assistance_request(&case.selection, &review.token)
        .unwrap();
    assert!(request.report.entities.is_empty());
    assert!(matches!(
        workspace.export(&case.selection, &review.token, root.path(), "export.txt"),
        Err(Error::ReviewPending)
    ));
    workspace
        .approve(
            &case.selection,
            &review.token,
            ReviewEdits {
                added: vec![ManualSpan {
                    start: original.find("GABARIT").unwrap(),
                    end: original.len(),
                    category: Category::Person,
                    separate: false,
                }],
                ..ReviewEdits::default()
            },
        )
        .unwrap();
    workspace
        .export(&case.selection, &review.token, root.path(), "export.txt")
        .unwrap();
    let written = fs::read_to_string(root.path().join("export.txt")).unwrap();
    assert!(!written.contains("GABARIT"));
    let restored = workspace.restore(&case.selection, &written).unwrap();
    assert_eq!(restored.plain_text, original);
}

/// Seed the real DPAPI store on a disposable Windows runner. The desktop
/// subsequently reads it via production IPC; there is no fixture IPC command.
#[cfg(windows)]
#[test]
#[ignore = "only the hosted WebView2 regression runner may seed its temporary profile"]
fn seed_native_historical_restore_probe() {
    use anonym_service::{OcrReviewedPage, document::OcrReviewSource};
    let hosted = |key| std::env::var(key).unwrap_or_default();
    assert_eq!(hosted("GITHUB_ACTIONS"), "true");
    assert_eq!(hosted("RUNNER_ENVIRONMENT"), "github-hosted");
    let temp = PathBuf::from(hosted("RUNNER_TEMP")).canonicalize().unwrap();
    let root = temp.join("pc57-restore-witness").canonicalize().unwrap();
    assert_eq!(root.parent(), Some(temp.as_path()));
    let db_root = dirs::data_local_dir().unwrap().join("PseudoCraft");
    assert!(!db_root.exists(), "the hosted profile must be fresh");
    let scenario = hosted("PC57_RESTORE_SCENARIO");
    assert!(matches!(scenario.as_str(), "minimal" | "extended"));
    let extended = scenario == "extended";
    let original =
        "Le gabarit reste à relire.\nContact : service@exemple.invalid.\nRelire le gabarit.";
    let source = if extended {
        let pdf = root.join("synthetic-webview.pdf");
        fs::write(
            &pdf,
            include_bytes!(
                "../../../../../../crates/anonym-service/tests/fixtures/ocr-review/printed.pdf"
            ),
        )
        .unwrap();
        pdf
    } else {
        let txt = root.join("synthetic-witness.txt");
        fs::write(&txt, original.as_bytes()).unwrap();
        txt
    };
    let spans: Vec<_> = original
        .match_indices("gabarit")
        .map(|(start, word)| ByteSpan {
            start,
            end: start + word.len(),
        })
        .collect();
    let edits = |alias: &str, generation| ReviewEdits {
        added: spans
            .iter()
            .map(|span| ManualSpan {
                start: span.start,
                end: span.end,
                category: Category::Person,
                separate: false,
            })
            .collect(),
        mapping: spans
            .iter()
            .map(|&span| MappingEdit {
                span,
                target: MappingTarget::Replacement {
                    anchor: spans[0],
                    generation,
                    alias: Some(alias.into()),
                },
            })
            .collect(),
        ..ReviewEdits::default()
    };
    let mut workspace = Workspace::default();
    workspace.initialize(false).unwrap();
    let case = workspace.create("PC57 témoin restauration").unwrap();
    let inspection = workspace.import_revision(&case.selection).unwrap();
    let revision = inspection.revision_id().to_owned();
    let draft = if extended {
        inspection
            .inspect_ocr(
                OcrReviewSource::from_test_fixture(&source).unwrap(),
                vec![OcrReviewedPage::Transcribed(original.into())],
                &mut Fixture,
            )
            .unwrap()
    } else {
        inspection.inspect_txt(&source, &mut Fixture).unwrap()
    };
    let mut review = workspace.begin(&case.selection, revision, draft).unwrap();
    let mut selection = case.selection.clone();
    let mut exports = Vec::new();
    for (index, base) in ["Luc Valdepin", "Emma Brumeflor"].into_iter().enumerate() {
        let approved = workspace
            .approve(&selection, &review.token, edits(base, index as u32 + 1))
            .unwrap();
        let emitted = approved
            .text
            .strip_prefix("Le ")
            .unwrap()
            .split_once(" reste")
            .unwrap()
            .0;
        assert_ne!(emitted, "gabarit");
        assert_eq!(approved.text.matches(emitted).count(), 2);
        let extension = if extended { "md" } else { "txt" };
        let name = format!("probe-{}.{extension}", index + 1);
        let record = workspace
            .export(&selection, &review.token, &root, &name)
            .unwrap();
        let artifact = fs::read_to_string(root.join(&name)).unwrap();
        assert_eq!(artifact.matches(emitted).count(), 2);
        let alias_matches = workspace.restore(&selection, emitted).unwrap().plain_text == "gabarit";
        let bytes_match = workspace.restore(&selection, &artifact).unwrap().plain_text == original;
        exports.push(serde_json::json!({"name": name, "id": record.id, "alias": emitted, "projection": approved.text,
            "backend_alias_exact": alias_matches, "backend_file_exact": bytes_match}));
        if index == 0 {
            drop(workspace);
            workspace = Workspace::default();
            workspace.initialize(false).unwrap();
            selection = workspace
                .open(Some(case.case.id.clone()))
                .unwrap()
                .unwrap()
                .selection;
            review = workspace.reopen_mappings(&selection, &record.id).unwrap();
        }
    }
    fs::write(
        root.join("witness.json"),
        serde_json::to_vec(&serde_json::json!({
            "source": original, "exports": exports, "scenario": scenario
        }))
        .unwrap(),
    )
    .unwrap();
}

#[test]
fn exact_group_confirmation_uses_scoped_members_and_restores_after_reopening() {
    use anonym_core::inference::{NemoEntity, NemoOutput, NemoProfile};

    const NAME: &str = "Édith Verna";
    const SOURCE: &str = "Édith Verna signe.\r\nÉdith Verna confirme.\r\nÉdith Verna répond.\r\n";
    const CHILD: &str = "PSEUDOCRAFT_NATIVE_S2_RESTART_TEST_DIR";
    const RESTART_TEST: &str = "experimental::workspace::tests::exact_group_confirmation_uses_scoped_members_and_restores_after_reopening";

    if let Some(directory) = std::env::var_os(CHILD) {
        let directory = PathBuf::from(directory);
        let (case_id, _, operation_id): (String, String, String) =
            serde_json::from_slice(&fs::read(directory.join("fixture-ids.json")).unwrap()).unwrap();
        let mut workspace = open(&directory.join("cases.sqlite3"));
        let case = workspace.open(Some(case_id)).unwrap().unwrap();
        let selection = &case.selection;
        let output = fs::read(directory.join("group-output.txt")).unwrap();
        let restored = workspace
            .restore(selection, std::str::from_utf8(&output).unwrap())
            .unwrap();
        assert_eq!(restored.plain_text.as_bytes(), SOURCE.as_bytes());
        let reopened = workspace.reopen_mappings(selection, &operation_id).unwrap();
        let wire = |advanced| {
            workspace
                .review_diagnostic(selection, &reopened.token, advanced)
                .unwrap()
        };
        let aggregate: serde_json::Value = serde_json::from_slice(&wire(false)).unwrap();
        assert_eq!(aggregate["evidence_status"]["review_origin"], "reopened");
        assert_eq!(
            aggregate["evidence_status"]["product_and_automatic_family_proofs"],
            "complete"
        );
        assert_eq!(aggregate["rust_initial_review_rows"], 3);
        assert!(aggregate.get("geometry").is_none());
        let detail = wire(true);
        let text = std::str::from_utf8(&detail).unwrap();
        for secret in [
            NAME,
            "group-source.txt",
            reopened.token.as_str(),
            operation_id.as_str(),
        ] {
            assert!(!text.contains(secret));
        }
        let trace: serde_json::Value = serde_json::from_slice(&detail).unwrap();
        assert_eq!(trace["evidence_status"]["review_origin"], "reopened");
        assert_eq!(trace["product_rows_total"], 3);
        assert_eq!(trace["initial_pending_total"], 3);
        assert_eq!(trace["proposal_groups"][0]["members_total"], 3);
        assert!(
            trace["proposal_groups"][0]["members"]
                .as_array()
                .unwrap()
                .iter()
                .all(|member| {
                    !member["vetoes"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .any(|veto| veto == "non_exact_native_range")
                })
        );
        // A historical export does not authorize or certify a new preview.
        assert!(trace["approved_preview"].is_null());
        fs::write(directory.join("native-restart-verified"), b"verified").unwrap();
        return;
    }

    struct GroupFixture;

    impl InferenceEngine for GroupFixture {
        fn infer(&mut self, _: InferenceInput<'_>) -> Result<Vec<EntitySpan>, InferenceError> {
            Err(InferenceError::InvalidInput)
        }

        fn final_nemo_entities(
            &mut self,
            text: &str,
        ) -> Result<Option<NemoOutput>, InferenceError> {
            Ok(Some(NemoOutput {
                profile: NemoProfile::ExperimentalS2,
                llm_enabled: false,
                evidence: Default::default(),
                entities: text
                    .match_indices(NAME)
                    .map(|(start, name)| NemoEntity {
                        start,
                        end: start + name.len(),
                        label: "person_name".into(),
                        source: "fallback".into(),
                        score: Some(0.9),
                    })
                    .collect(),
            }))
        }
    }

    let root = tempfile::tempdir().unwrap();
    let database = root.path().join("cases.sqlite3");
    let source = root.path().join("group-source.txt");
    fs::write(&source, SOURCE).unwrap();
    let mut workspace = open(&database);
    let case = workspace.create("Dossier fictif").unwrap();
    let scope = &case.selection;
    let review = import_document(&mut workspace, scope, &source, &mut GroupFixture).unwrap();
    assert_eq!(review.identifier_reviews.len(), 3);
    let summary: serde_json::Value = serde_json::from_slice(
        &workspace
            .review_diagnostic(scope, &review.token, false)
            .unwrap(),
    )
    .unwrap();
    assert_eq!(summary["rust_initial_review_rows"], 3);
    assert!(summary.get("geometry").is_none());
    let initial: serde_json::Value = serde_json::from_slice(
        &workspace
            .review_diagnostic(scope, &review.token, true)
            .unwrap(),
    )
    .unwrap();
    assert_eq!(initial["initial_pending_total"], 3);
    assert!(initial["approved_preview"].is_null());
    assert_eq!(initial["proposal_groups"][0]["members_total"], 3);
    let proposal = &review.grouped_review[0];
    assert!(proposal.vetoes.is_empty());
    assert_eq!(proposal.members.len(), 3);
    let spans: Vec<_> = proposal.members.iter().map(|member| member.span).collect();
    let preview = workspace
        .suggest_group_alias(
            scope,
            &review.token,
            proposal.id,
            &spans[..2],
            false,
            &[],
            None,
        )
        .unwrap();
    assert!(matches!(
        workspace.suggest_group_alias(
            scope,
            &review.token,
            proposal.id,
            &spans[1..],
            false,
            &[],
            Some(&preview.alias)
        ),
        Err(Error::ReviewExpired)
    ));
    assert!(matches!(
        workspace.suggest_group_alias(
            scope,
            "stale-token",
            proposal.id,
            &spans[..2],
            false,
            &[],
            Some(&preview.alias)
        ),
        Err(Error::ReviewExpired)
    ));
    let confirmed = workspace
        .suggest_group_alias(
            scope,
            &review.token,
            proposal.id,
            &spans[..2],
            false,
            &[],
            Some(&preview.alias),
        )
        .unwrap();
    assert_eq!(confirmed.alias, preview.alias);
    assert_eq!(confirmed.rendered, preview.rendered);
    assert!(matches!(
        workspace.suggest_group_alias(
            scope,
            &review.token,
            proposal.id,
            &spans[..2],
            false,
            &[],
            Some(&preview.alias)
        ),
        Err(Error::ReviewExpired)
    ));
    assert_eq!(workspace.snapshot(scope).unwrap().mapping_count, 0);
    assert_eq!(
        workspace
            .review(scope, Some(&review.token))
            .unwrap()
            .unwrap()
            .identifier_reviews
            .len(),
        3
    );

    // Mirror one front-end group confirmation, then decide separately about
    // the third member. The unselected span gets no target from that group.
    let target = MappingTarget::Replacement {
        anchor: spans[0],
        generation: 1,
        alias: Some(confirmed.alias),
    };
    let edits = ReviewEdits {
        decisions: vec![ReviewDecision::Separate; 3],
        mapping: spans[..2]
            .iter()
            .map(|span| MappingEdit {
                span: *span,
                target: target.clone(),
            })
            .collect(),
        ..ReviewEdits::default()
    };
    let Approval::Prepared { prepared } = workspace
        .approve_review(scope, &review.token, edits.clone(), true, None)
        .unwrap()
    else {
        panic!("preparation must be non-authorizing");
    };
    assert_eq!(prepared.replacements.len(), 3);
    let planned: serde_json::Value = serde_json::from_slice(
        &workspace
            .review_diagnostic(scope, &review.token, true)
            .unwrap(),
    )
    .unwrap();
    assert!(planned["approved_preview"].is_null());
    assert_eq!(planned["product_rows"], initial["product_rows"]);
    assert!(matches!(
        workspace.export(scope, &review.token, root.path(), "unapproved.txt"),
        Err(Error::ReviewPending)
    ));
    assert!(!root.path().join("unapproved.txt").exists());
    let Approval::Approved(approved) = workspace
        .approve_review(scope, &review.token, edits, false, Some(&prepared.stamp))
        .unwrap()
    else {
        panic!("unchanged prepared preview must approve");
    };
    assert_eq!(approved.substitutions, 3);
    assert!(!approved.text.contains(NAME));
    assert_eq!(approved.text.matches(&confirmed.rendered).count(), 2);

    let trace = workspace
        .review_diagnostic(scope, &review.token, true)
        .unwrap();
    let wire = std::str::from_utf8(&trace).unwrap();
    for secret in [NAME, &confirmed.rendered, "group-source.txt", &review.token] {
        assert!(!wire.contains(secret));
    }
    let trace: serde_json::Value = serde_json::from_str(wire).unwrap();
    let final_plan = &trace["approved_preview"];
    assert_eq!(final_plan["stage"], "rust_approved_preview_not_published");
    assert_eq!(final_plan["verified_preview_replacements_total"], 3);
    assert_eq!(final_plan["final_plan_rows_total"], 3);
    assert_eq!(final_plan["mapping_edits_total"], 2);
    assert_eq!(final_plan["decisions_total"], 3);
    assert_eq!(final_plan["guard_additions_total"], 0);
    assert_eq!(
        trace["initial_pending"][0]["span_id"],
        initial["initial_pending"][0]["span_id"]
    );

    let operation = workspace
        .export(scope, &review.token, root.path(), "group-output.txt")
        .unwrap();
    let revision_id = operation.details.unwrap().revision_id;
    assert_eq!(
        fs::read(root.path().join("group-output.txt")).unwrap(),
        approved.text.as_bytes()
    );
    assert!(
        workspace
            .review_diagnostic(scope, &review.token, false)
            .is_err()
    );
    fs::write(
        root.path().join("fixture-ids.json"),
        serde_json::to_vec(&(&scope.case_id, &revision_id, &operation.id)).unwrap(),
    )
    .unwrap();
    drop(workspace);

    let result = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", RESTART_TEST, "--nocapture"])
        .env(CHILD, root.path())
        .output()
        .unwrap();
    assert!(
        result.status.success(),
        "new process did not complete the DPAPI witness: {} {}",
        String::from_utf8_lossy(&result.stdout),
        String::from_utf8_lossy(&result.stderr),
    );
    assert_eq!(
        fs::read(root.path().join("native-restart-verified")).unwrap(),
        b"verified",
    );
}

/// The names fixtures, imported through the native draft entry point.
#[cfg(feature = "names-dictionary")]
mod names_dictionary {
    use super::*;
    use anonym_core::inference::{
        NemoEntity, NemoOutput, NemoProfile, nominal_evidence::NominalEvidence,
    };
    use anonym_service::NameAction;
    use sha2::{Digest, Sha256};
    use std::collections::BTreeSet;

    /// Stands in for the native C11 engine: every `(surface, label, role)` is one
    /// final row, a role marking the person evidence. The service tests run the same
    /// fixture on Linux.
    struct Injected(
        &'static [(&'static str, &'static str, &'static str)],
        Option<NominalEvidence>,
    );

    impl InferenceEngine for Injected {
        fn infer(&mut self, _: InferenceInput<'_>) -> Result<Vec<EntitySpan>, InferenceError> {
            panic!("a names inspection uses the injected NeMo output")
        }

        fn final_nemo_entities(
            &mut self,
            text: &str,
        ) -> Result<Option<NemoOutput>, InferenceError> {
            let (mut entities, mut rows) = (Vec::new(), Vec::new());
            for &(surface, label, role) in self.0 {
                let start = text.find(surface).unwrap();
                let end = start + surface.len();
                entities.push(NemoEntity {
                    start,
                    end,
                    label: label.into(),
                    score: Some(0.91),
                    source: "fallback".into(),
                });
                if !role.is_empty() {
                    rows.push(serde_json::json!(
                        {"start": start, "end": end, "role": role, "score": 0.91}
                    ));
                }
            }
            entities.sort_by_key(|e| e.start);
            let digest: [u8; 32] = Sha256::digest(text.as_bytes()).into();
            self.1 = Some(
                serde_json::from_value(serde_json::json!({"source_sha256": digest, "rows": rows}))
                    .unwrap(),
            );
            Ok(Some(NemoOutput {
                profile: NemoProfile::ExperimentalS2,
                llm_enabled: false,
                evidence: Default::default(),
                entities,
            }))
        }

        fn take_c11_functional_nominal(&mut self) -> NominalEvidence {
            self.1.take().unwrap()
        }
    }

    /// "Écrire à l'IA" as the commands run it, up to the clipboard.
    fn prepare(
        workspace: &mut Workspace,
        selection: &Selection,
        typed: &str,
        engine: &mut Injected,
    ) -> super::super::message::Prepared {
        workspace.discard_message(selection).unwrap();
        let inspection = workspace.import_revision(selection).unwrap();
        let revision = inspection.revision_id().to_owned();
        let message = workspace
            .message_text(selection, &revision, typed, &[])
            .unwrap();
        let draft = inspection.inspect_message(&message, engine).unwrap();
        workspace
            .begin_message(selection, revision, draft, message)
            .unwrap()
    }

    /// What the screen sends with a copy: its choices and the stamp it showed.
    fn shown(
        workspace: &mut Workspace,
        selection: &Selection,
        review: &Review,
    ) -> (ReviewEdits, String) {
        let edits = || ReviewEdits {
            name_decisions: review.name_decisions.clone(),
            ..Default::default()
        };
        let Approval::Prepared { prepared } = workspace
            .approve_review(selection, &review.token, edits(), true, None)
            .unwrap()
        else {
            panic!("a preparation writes nothing")
        };
        (edits(), prepared.stamp)
    }

    #[test]
    fn a_message_is_saved_in_the_case_before_its_text_is_handed_out() {
        let root = tempfile::tempdir().unwrap();
        let mut workspace = open(&root.path().join("cases.sqlite3"));
        let selection = workspace.create("Dossier fictif").unwrap().selection;
        let head = |workspace: &Workspace| {
            let store = workspace.store().unwrap();
            store.case(&selection.case_id).unwrap().active_revision
        };
        let typed = "Que veut M. Armand Solvaret ?";
        let mut engine = Injected(&[("Armand Solvaret", "person_name", "full_name")], None);
        let prepared = prepare(&mut workspace, &selection, typed, &mut engine);
        // A message is not a document to close, resume or export.
        assert!(!workspace.needs_close_confirmation());
        assert!(workspace.review(&selection, None).unwrap().is_none());
        assert!(
            workspace
                .export(&selection, &prepared.review.token, root.path(), "safe.txt")
                .is_err()
        );
        let before = head(&workspace);
        let token = prepared.review.token.clone();
        let (edits, stamp) = shown(&mut workspace, &selection, &prepared.review);
        let nothing = BTreeSet::new();
        // Another copy than the one shown: nothing saved, nothing handed out.
        assert!(
            workspace
                .copy_message(&selection, &token, edits, &nothing, &"0".repeat(64))
                .is_err()
        );
        assert_eq!(head(&workspace), before);

        let (edits, stamp_again) = shown(&mut workspace, &selection, &prepared.review);
        assert_eq!(stamp, stamp_again);
        let text = workspace
            .copy_message(&selection, &token, edits, &nothing, &stamp)
            .unwrap();
        assert!(!text.contains("Solvaret") && !text.contains("Armand"));
        assert_ne!(head(&workspace), before);
        let restored = workspace
            .store()
            .unwrap()
            .restore_pasted(&selection.case_id, &text)
            .unwrap();
        assert_eq!(restored.plain_text, typed);
        // A second click gives the same text and saves nothing more.
        let saved = head(&workspace);
        let again = workspace
            .copy_message(&selection, &token, ReviewEdits::default(), &nothing, &stamp)
            .unwrap();
        assert_eq!((again.as_str(), head(&workspace)), (text.as_str(), saved));
    }

    #[test]
    fn a_message_is_not_copied_while_a_doubt_is_open() {
        let root = tempfile::tempdir().unwrap();
        let mut workspace = open(&root.path().join("cases.sqlite3"));
        let selection = workspace.create("Dossier fictif").unwrap().selection;
        let mut engine = Injected(&[], None);
        // A word the lists do not know: asked, not silently left readable.
        let prepared = prepare(&mut workspace, &selection, "Vu avec Zorglub.", &mut engine);
        assert_eq!(prepared.suspects, ["Zorglub"]);
        let token = prepared.review.token.clone();
        let (edits, stamp) = shown(&mut workspace, &selection, &prepared.review);
        assert!(matches!(
            workspace.copy_message(&selection, &token, edits, &BTreeSet::new(), &stamp),
            Err(Error::ReviewPending)
        ));
        // The user leaves it: their choice.
        let (edits, stamp) = shown(&mut workspace, &selection, &prepared.review);
        let left = BTreeSet::from(["Zorglub".to_owned()]);
        let text = workspace
            .copy_message(&selection, &token, edits, &left, &stamp)
            .unwrap();
        assert_eq!(text.as_str(), "Vu avec Zorglub.");

        // A question about the typed text blocks too.
        let prepared = prepare(&mut workspace, &selection, "julien est venu", &mut engine);
        assert_eq!(prepared.questions.len(), 1);
        let token = prepared.review.token.clone();
        let (edits, stamp) = shown(&mut workspace, &selection, &prepared.review);
        assert!(matches!(
            workspace.copy_message(&selection, &token, edits, &left, &stamp),
            Err(Error::ReviewPending)
        ));
        // The token of a replaced message copies nothing.
        prepare(&mut workspace, &selection, "Bonjour.", &mut engine);
        assert!(matches!(
            workspace.copy_message(&selection, &token, ReviewEdits::default(), &left, &stamp),
            Err(Error::ReviewExpired)
        ));
    }

    const NAMES_DOSSIER: &str = "M. Armand Solvaret signe.\r\nContact : premier@bureau.invalid.\r\n\
        Le zarbu Solvaret conseille.\r\nLa société Brumelle Conseil facture vers Zorvany.\r\n";

    fn begin(
        workspace: &mut Workspace,
        selection: &Selection,
        source: &Path,
        engine: &mut Injected,
    ) -> Review {
        let anonym_service::document::Loaded::Review(input) =
            anonym_service::document::load(source).unwrap()
        else {
            panic!("this fixture must enter the TXT import path")
        };
        let inspection = workspace.import_revision(selection).unwrap();
        let revision = inspection.revision_id().to_owned();
        let draft = inspection.inspect_loaded_names(input, engine).unwrap();
        assert!(draft.is_names());
        workspace.begin(selection, revision, draft).unwrap()
    }

    fn masks(count: usize) -> ReviewEdits {
        ReviewEdits {
            decisions: vec![ReviewDecision::Mask; count],
            ..Default::default()
        }
    }

    #[test]
    fn names_review_decides_exports_reopens_and_restores_exactly() {
        let root = tempfile::tempdir().unwrap();
        let database = root.path().join("cases.sqlite3");
        let mut workspace = open(&database);
        let selection = workspace.create("Dossier fictif").unwrap().selection;
        let source = root.path().join("synthetic.txt");
        fs::write(&source, NAMES_DOSSIER).unwrap();
        let mut engine = Injected(
            &[
                ("Armand Solvaret", "person_name", "full_name"),
                ("zarbu Solvaret", "city", ""),
                ("Brumelle Conseil", "organization_name", ""),
                ("Zorvany", "city", ""),
            ],
            None,
        );
        let opened = begin(&mut workspace, &selection, &source, &mut engine);
        assert_eq!(opened.analysis_route, Some("c11_names"));
        assert!(opened.grouped_review.is_empty());
        let map = opened.names.as_ref().unwrap();
        assert!(!map.names.is_empty());
        assert!(map.names.iter().all(|name| name.status == "auto"));
        assert_eq!(opened.identifier_reviews.len(), 2);
        let refreshed = workspace
            .review(&selection, Some(&opened.token))
            .unwrap()
            .unwrap();
        assert_eq!(
            serde_json::to_value(&opened).unwrap(),
            serde_json::to_value(&refreshed).unwrap()
        );

        let actions = vec![NameAction::NotAName {
            key: "solvaret".into(),
        }];
        // A decision made against another name map is refused.
        assert!(matches!(
            workspace.decide_names(&selection, &opened.token, "stale", actions.clone(), &[]),
            Err(Error::InvalidReview)
        ));
        let decided = workspace
            .decide_names(
                &selection,
                &opened.token,
                &map.revision,
                actions.clone(),
                &[ReviewDecision::Mask, ReviewDecision::Mask],
            )
            .unwrap();
        assert_eq!(decided.dropped_decisions, 1);
        assert!(matches!(
            decided.decisions[..],
            [ReviewDecision::Automatic, ReviewDecision::Mask]
        ));
        assert_ne!(
            decided.review.names.as_ref().unwrap().revision,
            map.revision
        );
        assert_eq!(decided.review.name_decisions, actions);
        let reopened = workspace
            .review(&selection, Some(&opened.token))
            .unwrap()
            .unwrap();
        assert_eq!(reopened.name_decisions, actions);
        assert_eq!(
            reopened.names.as_ref().unwrap().revision,
            decided.review.names.as_ref().unwrap().revision
        );
        // Approval must carry the decisions the displayed review depends on.
        assert!(matches!(
            workspace.approve(&selection, &opened.token, masks(2)),
            Err(Error::InvalidReview)
        ));
        let approved = workspace
            .approve(
                &selection,
                &opened.token,
                ReviewEdits {
                    name_decisions: actions,
                    decisions: vec![ReviewDecision::Substitute; 2],
                    ..Default::default()
                },
            )
            .unwrap();
        assert!(approved.text.contains("Solvaret signe"));
        assert!(!approved.text.contains("Armand"));
        assert!(!approved.text.contains("Brumelle"));
        assert!(!approved.text.contains("premier@bureau.invalid"));
        let record = workspace
            .export(&selection, &opened.token, root.path(), "safe.txt")
            .unwrap();
        let saved = serde_json::to_value(&record).unwrap();
        assert_eq!(saved["canEditMappings"], true);
        assert_eq!(saved["namesReview"], true);
        // What the screen showed when the copy was saved.
        let shown = |review: &Review| {
            let mut view = serde_json::to_value(review).unwrap();
            for field in ["token", "selection", "revisionId", "historicalEdits"] {
                view.as_object_mut().unwrap().remove(field);
            }
            view["names"].as_object_mut().unwrap().remove("revision");
            view
        };
        let before = shown(&decided.review);
        drop(workspace);

        let mut workspace = open(&database);
        let selection = workspace
            .open(Some(selection.case_id))
            .unwrap()
            .unwrap()
            .selection;
        let restored = workspace
            .restore(
                &selection,
                &fs::read_to_string(root.path().join("safe.txt")).unwrap(),
            )
            .unwrap();
        assert_eq!(restored.plain_text.as_bytes(), NAMES_DOSSIER.as_bytes());

        // Back to the same screen, with every choice and without the model.
        let again = workspace.reopen_mappings(&selection, &record.id).unwrap();
        assert_eq!(shown(&again), before);
        let view = serde_json::to_value(&again).unwrap();
        assert_eq!(
            view["historicalEdits"]["decisions"],
            serde_json::to_value([ReviewDecision::Substitute; 2]).unwrap()
        );
        workspace
            .approve(
                &selection,
                &again.token,
                ReviewEdits {
                    name_decisions: again.name_decisions.clone(),
                    decisions: vec![ReviewDecision::Substitute; 2],
                    ..Default::default()
                },
            )
            .unwrap();
        workspace
            .export(&selection, &again.token, root.path(), "again.txt")
            .unwrap();
        assert_eq!(
            fs::read(root.path().join("again.txt")).unwrap(),
            fs::read(root.path().join("safe.txt")).unwrap()
        );

        // A correction suggests the same file, which only a confirmation replaces.
        let again = workspace.reopen_mappings(&selection, &record.id).unwrap();
        workspace
            .approve(
                &selection,
                &again.token,
                ReviewEdits {
                    name_decisions: again.name_decisions.clone(),
                    decisions: vec![ReviewDecision::Substitute; 2],
                    ..Default::default()
                },
            )
            .unwrap();
        let (directory, filename) = workspace
            .corrected_destination(&selection, &again.token, "txt")
            .unwrap();
        assert_eq!(filename, "safe.txt");
        let old = fs::read(root.path().join("safe.txt")).unwrap();
        assert!(matches!(
            workspace.export(&selection, &again.token, &directory, &filename),
            Err(Error::DestinationOccupied)
        ));
        assert_eq!(fs::read(root.path().join("safe.txt")).unwrap(), old);
        workspace
            .export_replacing(&selection, &again.token, &directory, &filename)
            .unwrap();
        // Same choices, so the same bytes, in a new file which replaced the old.
        assert_eq!(fs::read(root.path().join("safe.txt")).unwrap(), old);
        let history = serde_json::to_value(workspace.snapshot(&selection).unwrap()).unwrap();
        let replaced: Vec<_> = history["documents"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|document| document["replaced"] == true)
            .map(|document| document["id"].clone())
            .collect();
        assert_eq!(replaced, [serde_json::json!(record.id)]);

        fs::remove_file(&source).unwrap();
        assert!(matches!(
            workspace.reopen_mappings(&selection, &record.id),
            Err(Error::SourceChanged)
        ));
    }

    #[test]
    fn a_names_review_keeps_a_listed_value_in_clear_until_undone() {
        let text = "M. Armand Solvaret demeurant \u{e0} Quimper.\r\nIl revient \u{e0} Quimper.\r\n";
        let root = tempfile::tempdir().unwrap();
        let mut workspace = open(&root.path().join("cases.sqlite3"));
        let selection = workspace.create("Dossier fictif").unwrap().selection;
        let source = root.path().join("synthetic.txt");
        fs::write(&source, text).unwrap();
        let mut engine = Injected(&[("Armand Solvaret", "person_name", "full_name")], None);
        let opened = begin(&mut workspace, &selection, &source, &mut engine);
        let map = opened.names.as_ref().unwrap();
        assert_eq!(map.replaced.len(), 1);
        assert_eq!(map.replaced[0].occurrences.len(), 2);
        let start = text.find("Quimper").unwrap();
        let actions = vec![NameAction::KeepValue {
            start,
            end: start + "Quimper".len(),
        }];
        let decided = workspace
            .decide_names(
                &selection,
                &opened.token,
                &map.revision,
                actions.clone(),
                &[],
            )
            .unwrap();
        let kept = decided.review.names.as_ref().unwrap();
        assert!(kept.replaced.is_empty());
        assert!(kept.kept.iter().any(|v| v.original == "Quimper"));
        let approved = workspace
            .approve(
                &selection,
                &opened.token,
                ReviewEdits {
                    name_decisions: actions,
                    ..Default::default()
                },
            )
            .unwrap();
        assert!(approved.text.contains("revient \u{e0} Quimper"));
        assert!(!approved.text.contains("Armand"));
    }

    #[test]
    fn the_diagnostic_names_the_last_refused_preparation_and_its_stage() {
        let root = tempfile::tempdir().unwrap();
        let mut workspace = open(&root.path().join("cases.sqlite3"));
        let selection = workspace.create("Dossier fictif").unwrap().selection;
        let source = root.path().join("synthetic.txt");
        fs::write(&source, NAMES_DOSSIER).unwrap();
        let mut engine = Injected(
            &[
                ("Armand Solvaret", "person_name", "full_name"),
                ("zarbu Solvaret", "city", ""),
                ("Brumelle Conseil", "organization_name", ""),
                ("Zorvany", "city", ""),
            ],
            None,
        );
        let opened = begin(&mut workspace, &selection, &source, &mut engine);
        let refused = |workspace: &Workspace| -> serde_json::Value {
            let bytes = workspace
                .review_diagnostic(&selection, &opened.token, false)
                .unwrap();
            serde_json::from_slice::<serde_json::Value>(&bytes).unwrap()["lastRefusedPreparation"]
                .clone()
        };
        assert!(refused(&workspace).is_null());
        let bytes = workspace
            .review_diagnostic(&selection, &opened.token, false)
            .unwrap();
        let diagnostic: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        assert!(diagnostic["timings"]["namesPlanMs"].is_u64());
        let unanswered = ReviewEdits {
            decisions: vec![ReviewDecision::Automatic; 2],
            ..Default::default()
        };
        assert!(
            workspace
                .approve_review(&selection, &opened.token, unanswered, true, None)
                .is_err()
        );
        assert_eq!(
            refused(&workspace),
            serde_json::json!({"code": "identifier_review_required",
                "stage": "preparation", "succeededSince": false})
        );
        // The first question accepts only a substitution.
        let answered = ReviewEdits {
            decisions: vec![ReviewDecision::Substitute, ReviewDecision::Substitute],
            ..Default::default()
        };
        assert!(matches!(
            workspace.approve_review(&selection, &opened.token, answered, true, None),
            Ok(Approval::Prepared { .. })
        ));
        assert_eq!(refused(&workspace)["succeededSince"], true);
    }

    #[test]
    fn a_prepared_names_review_gives_the_automatic_phone_its_replacement() {
        let text = "M. Armand Solvaret signe.\r\nTel : 09.12.34.56.78.\r\n\
            Le zarbu Solvaret conseille.\r\nLa societe Brumelle Conseil facture.\r\n\
            Dossier 4521 ouvert vers Zorvany.\r\n";
        let root = tempfile::tempdir().unwrap();
        let mut workspace = open(&root.path().join("cases.sqlite3"));
        let selection = workspace.create("Dossier fictif").unwrap().selection;
        let source = root.path().join("synthetic.txt");
        fs::write(&source, text).unwrap();
        let mut engine = Injected(
            &[
                ("Armand Solvaret", "person_name", "full_name"),
                ("zarbu Solvaret", "city", ""),
                ("Brumelle Conseil", "organization_name", ""),
                ("4521", "employee_id", ""),
                ("Zorvany", "city", ""),
            ],
            None,
        );
        let opened = begin(&mut workspace, &selection, &source, &mut engine);
        let view = serde_json::to_value(&opened).unwrap();
        let questions = view["identifierReviews"].as_array().unwrap();
        assert!(questions.len() >= 3, "{} questions", questions.len());
        // Answered as on screen: only what each question declares it accepts.
        let decisions: Vec<_> = questions
            .iter()
            .enumerate()
            .map(|(i, question)| {
                if question["reason"] == "identifier" {
                    if question["canKeepInClear"] == true {
                        ReviewDecision::Keep
                    } else {
                        ReviewDecision::Substitute
                    }
                } else if i % 2 == 0 {
                    ReviewDecision::Mask
                } else {
                    ReviewDecision::Separate
                }
            })
            .collect();
        let edits = ReviewEdits {
            decisions,
            ..Default::default()
        };
        let Approval::Prepared { prepared } = workspace
            .approve_review(&selection, &opened.token, edits, true, None)
            .unwrap()
        else {
            panic!("a dry run returns the prepared replacements")
        };
        let prepared = serde_json::to_value(&prepared).unwrap();
        let start = text.find("09.12").unwrap();
        let phone = prepared["replacements"]
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["start"] == start)
            .expect("the phone has a replacement");
        assert_eq!(phone["category"], "phone_number");
        assert_ne!(phone["replacement"], "09.12.34.56.78");
    }

    #[test]
    fn an_open_name_question_refuses_approval_and_export() {
        let root = tempfile::tempdir().unwrap();
        let mut workspace = open(&root.path().join("cases.sqlite3"));
        let selection = workspace.create("Dossier fictif").unwrap().selection;
        let source = root.path().join("synthetic.txt");
        fs::write(&source, "Rose signe le bail.\r\n").unwrap();
        let mut engine = Injected(&[("Rose", "person_name", "full_name")], None);
        let opened = begin(&mut workspace, &selection, &source, &mut engine);
        assert_eq!(opened.names.as_ref().unwrap().names[0].status, "ask");
        assert!(matches!(
            workspace.approve(&selection, &opened.token, ReviewEdits::default()),
            Err(Error::IdentifierReviewRequired)
        ));
        assert!(matches!(
            workspace.export(&selection, &opened.token, root.path(), "unsafe.txt"),
            Err(Error::ReviewPending)
        ));
        assert!(!root.path().join("unsafe.txt").exists());
    }
}

#[test]
fn a_pdf_reviewed_by_name_is_saved_as_markdown_only() {
    assert_eq!(output_formats(true, false, true), ["md"]);
    assert_eq!(output_formats(true, true, true), ["md"]);
    // A TXT stays a TXT, and the classic routes are unchanged.
    assert_eq!(output_formats(false, false, true), ["txt"]);
    assert_eq!(output_formats(true, false, false), ["txt"]);
    assert_eq!(output_formats(true, true, false), ["pdf", "md", "txt"]);
}
