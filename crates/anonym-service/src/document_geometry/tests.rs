use super::*;
use anonym_core::txt::ReplacementSpan;

fn span(start: usize, end: usize) -> ByteSpan {
    ByteSpan { start, end }
}

#[test]
fn native_ligatures_combining_marks_duplicate_quads_and_pages_keep_exact_byte_spans() {
    use crate::pdf::{Origin as P, Projection, Span};
    let text = "éﬁ\te\u{301}\n\néﬁ";
    let quad = [[1.0, 1.0], [3.0, 1.0], [3.0, 2.0], [1.0, 2.0]];
    let input = Projection {
        text: text.into(),
        spans: [
            (0, 5, 0, P::Glyph { quad }),
            (5, 6, 0, P::CellBreak),
            (6, 9, 0, P::Glyph { quad }),
            (9, 11, 1, P::PageBreak),
            (11, 16, 1, P::Glyph { quad }),
        ]
        .into_iter()
        .map(|(start, end, page, origin)| Span {
            start,
            end,
            page,
            origin,
        })
        .collect(),
        warnings: vec![],
        viewports: Vec::new(),
        native_rules: Vec::new(),
    };
    let doc = Document::from_pdfcraft(&input).unwrap();
    assert!(doc.matches(text));
    assert!(!doc.matches("aﬁ\te\u{301}\n\néﬁ"));
    assert_eq!(doc.pages()[0].blocks[0].elements, 0..3);
    assert_eq!(doc.pages()[1].blocks[0].elements, 3..5);
    assert!(doc.elements()[0].shape == doc.elements()[2].shape);
    assert_eq!(doc.elements()[2].bytes, span(6, 9));
    assert!(doc.pages().iter().all(|p| p.tables.is_empty()));
    assert_eq!(
        doc.elements()
            .iter()
            .map(|e| &text[e.bytes.start..e.bytes.end])
            .collect::<String>(),
        text
    );
}

#[test]
fn rejects_stale_and_non_boundary_maps_and_never_splits_a_replacement_across_cells() {
    let source = "éﬁ\te\u{301}";
    let doc = Document::new(
        source,
        vec![Page::default()],
        vec![
            Element {
                bytes: span(0, 5),
                page: 0,
                origin: Origin::NativeGlyph,
                shape: None,
            },
            Element {
                bytes: span(5, 6),
                page: 0,
                origin: Origin::Separator(Separator::Cell),
                shape: None,
            },
            Element {
                bytes: span(6, 9),
                page: 0,
                origin: Origin::NativeGlyph,
                shape: None,
            },
        ],
    )
    .unwrap();
    assert_eq!(
        map_replacements(
            &doc,
            source,
            "Alias\tY",
            &[
                ReplacementSpan {
                    source: span(0, 5),
                    output: span(0, 5)
                },
                ReplacementSpan {
                    source: span(6, 9),
                    output: span(6, 7)
                },
            ]
        ),
        Ok(vec![
            Placement::SingleElement(0),
            Placement::SingleElement(2)
        ])
    );
    assert_eq!(
        map_replacements(
            &doc,
            source,
            "Alias",
            &[ReplacementSpan {
                source: span(0, 9),
                output: span(0, 5)
            },]
        ),
        Ok(vec![Placement::Unassigned])
    );
    assert_eq!(
        map_replacements(
            &doc,
            source,
            "Alias",
            &[ReplacementSpan {
                source: span(1, 9),
                output: span(0, 5)
            },]
        ),
        Err(InvalidEvidence)
    );
    assert_eq!(
        map_replacements(
            &doc,
            "àﬁ\te\u{301}",
            "Alias",
            &[ReplacementSpan {
                source: span(0, 9),
                output: span(0, 5)
            },]
        ),
        Err(InvalidEvidence)
    );
}

#[test]
fn invalid_geometry_does_not_remove_text() {
    let d = Document::new(
        "x",
        vec![Page::default()],
        vec![Element {
            bytes: span(0, 1),
            page: 0,
            origin: Origin::OcrLine,
            shape: Some(Shape::Line {
                displayed: [f32::NAN, 0., 1., 1.],
                pdf: None,
            }),
        }],
    )
    .unwrap();
    assert!(d.elements()[0].shape.is_none());
    assert_eq!(d.pages()[0].anomalies, [Anomaly::GeometryUnavailable]);
    assert!(d.matches("x"));
}

#[test]
fn rectified_pixel_edges_map_to_non_square_source_crop_on_all_turns() {
    for (angle, anchor) in [
        (0, [10., 20.]),
        (90, [50., 20.]),
        (180, [50., 80.]),
        (270, [10., 80.]),
    ] {
        let frame = Frame {
            displayed_pixels: Some([100, 100]),
            ocr_input: Some(([10, 20, 50, 80], angle)),
            ..Frame::default()
        };
        assert_eq!(frame.ocr_edge_to_display([0., 0.]), Some(anchor));
        assert_eq!(frame.ocr_edge_to_display([61., 0.]), None);
        assert_eq!(frame.ocr_edge_to_display([f32::NAN, 0.]), None);
    }
    assert_eq!(Frame::default().ocr_edge_to_display([0., 0.]), None);
}

#[test]
fn spaced_digits_cannot_be_split_across_cells_or_used_as_merge_evidence() {
    let t = "-3\u{202f}019,47";
    let quad = |l, r| [[l, 10.], [r, 10.], [r, 15.], [l, 15.]];
    let elems = [
        Element {
            bytes: span(0, 2),
            page: 0,
            origin: Origin::NativeGlyph,
            shape: Some(Shape::NativeQuad(quad(8., 14.))),
        },
        Element {
            bytes: span(2, 5),
            page: 0,
            origin: Origin::Separator(Separator::Word),
            shape: None,
        },
        Element {
            bytes: span(5, t.len()),
            page: 0,
            origin: Origin::NativeGlyph,
            shape: Some(Shape::NativeQuad(quad(24., 37.))),
        },
    ];
    let runs = native_runs(t, &elems, 0..elems.len()).unwrap();
    assert_eq!(runs.len(), 1);
    assert_eq!(runs[0].elements, [0, 1, 2]);
    assert!(!runs[0].merge_witness);
    assert_eq!(runs[0].bounds, [8., 10., 37., 15.]);
}
