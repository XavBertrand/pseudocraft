use std::sync::Arc;

use m5b_native_pdf::{MAX_INPUT, Origin, Projection, Refusal, Warning, extract};

const NATIVE: &[u8] = include_bytes!("../fixtures/native.pdf");
const ROTATED: &[u8] = include_bytes!("../fixtures/rotated-crop.pdf");
const MIXED: &[u8] = include_bytes!("../fixtures/mixed.pdf");

fn projection(fixture: &[u8]) -> Projection {
    extract(Arc::new(fixture.to_vec())).expect("fixture should be in profile")
}

fn check_partition(projection: &Projection) {
    let mut start = 0;
    for span in &projection.spans {
        assert_eq!(span.start, start);
        assert!(span.end > start);
        let slice = projection
            .text
            .get(start..span.end)
            .expect("UTF-8 boundaries");
        match span.origin {
            Origin::Glyph { quad } => {
                assert!(quad.iter().flatten().all(|value| value.is_finite()));
                assert_ne!(quad[0], quad[1]);
                assert_ne!(quad[1], quad[2]);
            }
            Origin::WordBreak => assert_eq!(slice, " "),
            Origin::LineBreak => assert_eq!(slice, "\n"),
            Origin::ColumnBreak | Origin::PageBreak => assert_eq!(slice, "\n\n"),
        }
        start = span.end;
    }
    assert_eq!(start, projection.text.len());
}

#[test]
fn native_text_projection_preserves_unicode_and_maps_layout() {
    let result = projection(NATIVE);
    assert_eq!(
        result.text,
        "Élodie d’Arc-Lévy\nMontant 1 234,56 €\n\nL’accord\nAffiche créée\n\nDeuxième page"
    );
    assert_eq!(
        result.warnings,
        vec![
            Warning::VisibleTextOnly,
            Warning::InferredColumns { page: 0 }
        ]
    );
    check_partition(&result);

    let first = &result.spans[0];
    assert_eq!((first.start, first.end, first.page), (0, 2, 0));
    let ligature = result.text.find("fiche").unwrap();
    let span = result
        .spans
        .iter()
        .find(|span| span.start == ligature)
        .unwrap();
    assert_eq!(span.end, ligature + 2);
    assert!(matches!(span.origin, Origin::Glyph { .. }));

    assert!(
        result
            .spans
            .iter()
            .any(|span| span.page == 0 && matches!(span.origin, Origin::WordBreak))
    );
    assert!(
        result
            .spans
            .iter()
            .any(|span| span.page == 0 && matches!(span.origin, Origin::ColumnBreak))
    );
    let boundary = result
        .spans
        .iter()
        .find(|span| matches!(span.origin, Origin::PageBreak))
        .unwrap();
    assert_eq!(boundary.page, 1);
    assert_eq!(&result.text[boundary.end..], "Deuxième page");
    assert!(
        result
            .spans
            .iter()
            .filter(|span| span.start >= boundary.end)
            .all(|span| span.page == 1)
    );
    assert_eq!(result, projection(NATIVE));
}

#[test]
fn crop_and_rotation_use_display_space() {
    let result = projection(ROTATED);
    assert_eq!(result.text, "À côté d’Évry\nCADRE");
    assert_eq!(
        result.warnings,
        vec![
            Warning::VisibleTextOnly,
            Warning::CropApplied { page: 0 },
            Warning::RotationApplied { page: 0 }
        ]
    );
    check_partition(&result);
    let Origin::Glyph { quad } = result.spans[0].origin else {
        panic!("missing first glyph")
    };
    // Origin is the transformed crop corner. The first baseline is at (60, 40).
    for (actual, expected) in
        quad.into_iter()
            .zip([[60.0, 42.8], [69.338, 42.8], [69.338, 28.8], [60.0, 28.8]])
    {
        assert!(
            actual
                .into_iter()
                .zip(expected)
                .all(|(value, expected)| (value - expected).abs() < 0.01)
        );
    }
}

#[test]
fn mixed_page_has_a_typed_refusal_and_no_partial_projection() {
    assert_eq!(
        extract(Arc::new(MIXED.to_vec())),
        Err(Refusal::ImageContent { page: 0 })
    );
}

#[test]
fn malformed_and_oversize_inputs_return_typed_refusals() {
    assert_eq!(
        extract(Arc::new(b"%PDF-1.4\ninvalid".to_vec())),
        Err(Refusal::InvalidPdf)
    );
    assert_eq!(
        extract(Arc::new(vec![b' '; MAX_INPUT + 1])),
        Err(Refusal::InputTooLarge)
    );
}
