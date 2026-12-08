use super::*;
use anonym_core::txt::{ByteSpan, Category, Detection, MappingEdit, MappingTarget};

#[test]
fn shared_manual_alias_masks_two_mentions_and_restores_the_markdown_projection() {
    let root = tempfile::tempdir().unwrap();
    let database = root.path().join(DB);
    let source = root.path().join("manual-alias.pdf");
    let target = root.path().join("manual-alias.anon.md");
    fs::write(
        &source,
        include_bytes!("../../../../../tests/fixtures/ocr-review/signed.pdf"),
    )
    .unwrap();

    let mut store = open(&database);
    let case = store.create_case("Synthetic manual alias").unwrap();
    let exact = "Équipe 📎 GABARIT\nPuis GABARIT";
    let mut draft = store
        .txt_inspection(&case.id, &case.active_revision)
        .unwrap()
        .inspect_ocr(
            ocr_source(&source, 1),
            vec![OcrReviewedPage::Transcribed(exact.into())],
            &mut Fixture,
        )
        .unwrap();
    let plan = store
        .prepare_txt_review(&case.id, &case.active_revision, &mut draft)
        .unwrap();
    let first = exact.find("GABARIT").unwrap();
    let anchor = ByteSpan {
        start: exact.rfind("GABARIT").unwrap(),
        end: exact.len(),
    };
    let other = ByteSpan {
        start: first,
        end: first + "GABARIT".len(),
    };
    assert!(matches!(
        store.suggest_review_alias(
            &draft,
            ByteSpan {
                start: 1,
                end: anchor.end
            },
            Category::Person,
            &[],
        ),
        Err(ExportError::Txt(TxtError::InvalidSpan))
    ));
    let suggestion = store
        .suggest_review_alias(&draft, anchor, Category::Person, &[])
        .unwrap();
    let target_alias = MappingTarget::Replacement {
        anchor,
        generation: 1,
        alias: Some(suggestion.alias),
    };
    let report = draft.report_mut();
    for span in [other, anchor] {
        report
            .entities
            .push(Detection::manual(span, Category::Person));
    }
    let mapping = [other, anchor].map(|span| MappingEdit {
        span,
        target: target_alias.clone(),
    });
    report.apply_mapping(&plan, &mapping).unwrap();
    let preview = store
        .preview_txt(&case.id, &case.active_revision, &mut draft)
        .unwrap();
    assert_eq!(preview.text.matches(&suggestion.rendered).count(), 2);

    let entry = store
        .export_ocr_markdown(&case.id, &case.active_revision, draft, &target)
        .unwrap();
    let artifact = fs::read_to_string(&target).unwrap();
    assert_eq!(artifact.matches(&suggestion.rendered).count(), 2);
    assert!(!artifact.contains("GABARIT"));
    fs::remove_file(source).unwrap();
    drop(store);
    let reopened = open(&database);
    let projection = reopened
        .original_markdown_projection(&entry, &artifact)
        .unwrap()
        .unwrap();
    assert_eq!(
        reopened
            .revision(&case.id, &entry.revision_id)
            .unwrap()
            .dictionary
            .restore(&projection)
            .plain_text,
        exact
    );
}
