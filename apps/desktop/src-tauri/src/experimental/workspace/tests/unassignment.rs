use super::*;

#[test]
fn deleted_alias_blocks_export_until_both_occurrences_are_reassigned() {
    let root = tempfile::tempdir().unwrap();
    let source = root.path().join("synthetic.txt");
    let original =
        "Blandine Liseron signe. Enfin Blandine Liseron confirme. Contact : aide@preuve.invalid.";
    fs::write(&source, original).unwrap();
    let mut workspace = open(&root.path().join("cases.sqlite3"));
    let case = workspace.create("Dossier synthétique").unwrap();
    let scope = &case.selection;
    let review = analyze(&mut workspace, scope, &source);
    let mentions: Vec<_> = original
        .match_indices("Blandine Liseron")
        .map(|(start, value)| ByteSpan {
            start,
            end: start + value.len(),
        })
        .collect();
    let added: Vec<_> = mentions
        .iter()
        .map(|span| ManualSpan {
            start: span.start,
            end: span.end,
            category: Category::Person,
            separate: false,
        })
        .collect();
    let previous_mapping = ReviewEdits {
        added: added.clone(),
        mapping: mentions
            .iter()
            .map(|span| MappingEdit {
                span: *span,
                target: MappingTarget::Replacement {
                    anchor: mentions[0],
                    generation: 1,
                    alias: Some("Camille Pervenche".into()),
                },
            })
            .collect(),
        ..ReviewEdits::default()
    };
    let Approval::Prepared { prepared: prior } = workspace
        .approve_review(scope, &review.token, previous_mapping, true, None)
        .unwrap()
    else {
        panic!("no previous map");
    };
    assert_eq!(
        prior
            .replacements
            .iter()
            .filter(|row| row.replacement == "Camille Pervenche")
            .count(),
        2
    );
    let unassigned = ReviewEdits {
        added: added.clone(),
        unassigned: mentions.clone(),
        ..ReviewEdits::default()
    };
    let Approval::Prepared { prepared } = workspace
        .approve_review(scope, &review.token, unassigned.clone(), true, None)
        .unwrap()
    else {
        panic!("no prepared map");
    };
    assert_eq!(prepared.replacements.len(), 1);
    assert_eq!(prepared.replacements[0].category, Category::Email);
    assert!(matches!(
        workspace.approve_review(
            scope,
            &review.token,
            unassigned.clone(),
            false,
            Some(&prepared.stamp)
        ),
        Err(Error::ReviewPending)
    ));
    assert!(matches!(
        workspace.approve(scope, &review.token, unassigned),
        Err(Error::ReviewPending)
    ));
    let filename = "refuse.md";
    assert!(matches!(
        workspace.export(scope, &review.token, root.path(), filename),
        Err(Error::ReviewPending)
    ));
    assert!(!root.path().join(filename).exists());
    let reassigned = ReviewEdits {
        added,
        mapping: mentions
            .iter()
            .map(|span| MappingEdit {
                span: *span,
                target: MappingTarget::Replacement {
                    anchor: mentions[0],
                    generation: 2,
                    alias: Some("Émilie Campanule".into()),
                },
            })
            .collect(),
        ..ReviewEdits::default()
    };
    let Approval::Prepared {
        prepared: refreshed,
    } = workspace
        .approve_review(
            scope,
            &review.token,
            reassigned.clone(),
            false,
            Some(&prepared.stamp),
        )
        .unwrap()
    else {
        panic!("stale detached map must be refreshed");
    };
    assert_eq!(refreshed.replacements.len(), 3);
    let Approval::Approved(approved) = workspace
        .approve_review(
            scope,
            &review.token,
            reassigned,
            false,
            Some(&refreshed.stamp),
        )
        .unwrap()
    else {
        panic!("current map must be approved");
    };
    assert_eq!(approved.text.matches("Émilie Campanule").count(), 2);
    assert!(!approved.text.contains("Blandine Liseron"));
    let record = workspace
        .export(scope, &review.token, root.path(), &approved.filename)
        .unwrap();
    let restoration = workspace
        .restore(
            scope,
            &RestoreTarget {
                revision_id: record.details.unwrap().revision_id,
                operation_id: Some(record.id),
            },
            &fs::read_to_string(root.path().join(&approved.filename)).unwrap(),
        )
        .unwrap();
    assert_eq!(restoration.plain_text, original);
}

#[test]
fn unassignment_rejects_nonidentity_partial_duplicate_and_still_mapped_spans() {
    let root = tempfile::tempdir().unwrap();
    let source = root.path().join("synthetic.txt");
    let original = "Blandine Liseron signe. Contact : aide@preuve.invalid.";
    fs::write(&source, original).unwrap();
    let mut workspace = open(&root.path().join("cases.sqlite3"));
    let case = workspace.create("Dossier synthétique").unwrap();
    let scope = &case.selection;
    let review = analyze(&mut workspace, scope, &source);
    let span = ByteSpan {
        start: 0,
        end: "Blandine Liseron".len(),
    };
    let email = &review.entities[0];
    assert_eq!(email.category, Category::Email);
    let email = ByteSpan {
        start: email.start,
        end: email.end,
    };
    for (spans, mapping) in [
        (vec![email], vec![]),
        (vec![ByteSpan { start: 0, end: 4 }], vec![]),
        (vec![span, span], vec![]),
        (
            vec![span],
            vec![MappingEdit {
                span,
                target: MappingTarget::New { anchor: span },
            }],
        ),
    ] {
        let attempt = ReviewEdits {
            added: vec![ManualSpan {
                start: span.start,
                end: span.end,
                category: Category::Person,
                separate: false,
            }],
            mapping,
            unassigned: spans,
            ..ReviewEdits::default()
        };
        assert!(matches!(
            workspace.approve_review(scope, &review.token, attempt, true, None),
            Err(Error::InvalidReview)
        ));
    }
}
