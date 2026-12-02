use anonym_service::pdf::{MAX_INPUT, Origin, Refusal, Warning, extract};
use sha2::{Digest, Sha256};

const LEGAL: &[u8] = include_bytes!("fixtures/legal.pdf");
const CROP: &[u8] = include_bytes!("fixtures/crop.pdf");
const PROBE_NATIVE: &[u8] = include_bytes!("../../../tools/m5b-native-pdf/fixtures/native.pdf");
const PROBE_CROP: &[u8] = include_bytes!("../../../tools/m5b-native-pdf/fixtures/rotated-crop.pdf");
const MIXED: &[u8] = include_bytes!("../../../tools/m5b-native-pdf/fixtures/mixed.pdf");

#[test]
fn legal_text_preserves_headers_footers_table_cells_and_provenance() {
    let result = extract(LEGAL.to_vec()).unwrap();
    assert_eq!(
        result.text,
        "Tribunal judiciaire — jugement\nDemanderesse : Élodie d’Arc-Lévy\nAudience : 14 octobre 2026\nGreffe — 1\n\nPièce\tObjet\tMontant\n1\tAffiche créée\t250 €\nGreffe — 2"
    );
    assert!(
        result
            .warnings
            .contains(&Warning::InferredTable { page: 1 })
    );
    let mut end = 0;
    for span in result.spans {
        assert_eq!(span.start, end);
        let text = &result.text[span.start..span.end];
        match span.origin {
            Origin::Glyph { quad } => {
                assert!(
                    quad.iter()
                        .flatten()
                        .all(|coordinate| coordinate.is_finite())
                );
                if text == "fi" {
                    assert_eq!(span.page, 1);
                }
            }
            Origin::PageBreak => {
                assert_eq!(span.page, 1);
                assert_eq!(text, "\n\n");
            }
            Origin::CellBreak => assert_eq!(text, "\t"),
            Origin::LineBreak => assert_eq!(text, "\n"),
            Origin::WordBreak => assert_eq!(text, " "),
            Origin::ColumnBreak => panic!("unexpected column break"),
        }
        end = span.end;
    }
    assert_eq!(end, result.text.len());
}

#[test]
fn projections_are_repeatable_and_follow_the_native_layout() {
    let result = extract(PROBE_NATIVE.to_vec()).unwrap();
    assert_eq!(
        result.text,
        "Élodie d’Arc-Lévy\nMontant 1 234,56 €\n\nL’accord\nAffiche créée\n\nDeuxième page"
    );
    assert!(
        result
            .warnings
            .contains(&Warning::InferredColumns { page: 0 })
    );
    let encoded = serde_json::to_vec(&result).unwrap();
    for _ in 0..5 {
        assert_eq!(
            encoded,
            serde_json::to_vec(&extract(PROBE_NATIVE.to_vec()).unwrap()).unwrap()
        );
    }
}

#[test]
fn rotation_and_crop_keep_relative_geometry_and_refuse_clipped_text() {
    let result = extract(CROP.to_vec()).unwrap();
    assert_eq!(result.text, "À côté d’Évry\nCADRE");
    assert!(result.warnings.contains(&Warning::CropApplied { page: 0 }));
    assert!(
        result
            .warnings
            .contains(&Warning::RotationApplied { page: 0 })
    );
    let Origin::Glyph { quad } = result.spans[0].origin else {
        panic!("missing glyph")
    };
    assert!((quad[0][0] - 60.0).abs() < 0.02);
    assert!((quad[0][1] - 42.8).abs() < 0.02);
    assert_eq!(
        extract(PROBE_CROP.to_vec()).err(),
        Some(Refusal::IncompleteExtraction { page: 0 })
    );
}

#[test]
fn malformed_mixed_hidden_and_unmapped_inputs_are_refused() {
    assert_eq!(
        extract(b"%PDF-1.4\nbroken".to_vec()).err(),
        Some(Refusal::InvalidPdf)
    );
    assert_eq!(
        extract(MIXED.to_vec()).err(),
        Some(Refusal::ImageContent { page: 0 })
    );
    assert_eq!(
        extract(include_bytes!("fixtures/hidden.pdf").to_vec()).err(),
        Some(Refusal::UnsupportedProfile { page: Some(0) })
    );
    for pdf in [
        include_bytes!("fixtures/missing.pdf").as_slice(),
        include_bytes!("fixtures/incorrect.pdf").as_slice(),
    ] {
        assert_eq!(
            extract(pdf.to_vec()).err(),
            Some(Refusal::UnreliableMapping { page: 0 })
        );
    }
}

#[test]
fn rejects_broken_cross_reference_and_corrupted_compressed_content() {
    fn offset(bytes: &[u8], needle: &[u8]) -> usize {
        bytes
            .windows(needle.len())
            .position(|window| window == needle)
            .unwrap()
    }
    let mut broken = LEGAL.to_vec();
    let xref_entry = offset(&broken, b"00000 n");
    broken[xref_entry - 11..xref_entry - 1].copy_from_slice(b"0000000000");
    assert_eq!(extract(broken).err(), Some(Refusal::InvalidPdf));

    let mut corrupt = LEGAL.to_vec();
    let filter = offset(&corrupt, b"/Filter /FlateDecode");
    let end = filter + offset(&corrupt[filter..], b"\nendstream");
    corrupt[end - 1] ^= 0x01;
    assert_eq!(extract(corrupt).err(), Some(Refusal::InvalidPdf));
}

#[test]
fn password_protected_pdf_is_refused_before_extraction() {
    use lopdf::{Document, EncryptionState, EncryptionVersion, Object, Permissions};

    let mut document = Document::load_mem(LEGAL).unwrap();
    let id = Object::string_literal("synthetic-fixture-id");
    document
        .trailer
        .set("ID", Object::Array(vec![id.clone(), id]));
    let state = EncryptionState::try_from(EncryptionVersion::V1 {
        document: &document,
        owner_password: "owner",
        user_password: "synthetic",
        permissions: Permissions::all(),
    })
    .unwrap();
    document.encrypt(&state).unwrap();
    let mut encrypted = Vec::new();
    document.save_to(&mut encrypted).unwrap();
    assert_eq!(extract(encrypted).err(), Some(Refusal::Encrypted));
}

#[test]
fn independent_file_page_decode_and_work_limits_are_enforced() {
    assert_eq!(
        extract(vec![0; MAX_INPUT + 1]).err(),
        Some(Refusal::InputTooLarge)
    );
    assert_eq!(
        extract(include_bytes!("fixtures/pages-limit.pdf").to_vec()).err(),
        Some(Refusal::TooManyPages)
    );
    assert_eq!(
        extract(include_bytes!("fixtures/decode-limit.pdf").to_vec()).err(),
        Some(Refusal::DecodedResourceLimit { page: 0 })
    );
    assert_eq!(
        extract(include_bytes!("fixtures/work-limit.pdf").to_vec()).err(),
        Some(Refusal::WorkLimit { page: 0 })
    );
    assert!(matches!(
        extract(include_bytes!("fixtures/text-limit.pdf").to_vec()),
        Err(Refusal::TextLimit { .. })
    ));
}

#[test]
#[ignore = "release measurement and cross-platform projection digest"]
fn measure_production_extraction() {
    for (name, bytes) in [("legal", LEGAL), ("columns", PROBE_NATIVE), ("crop", CROP)] {
        let start = std::time::Instant::now();
        let projection = extract(bytes.to_vec()).unwrap();
        let elapsed = start.elapsed();
        let hash = Sha256::digest(serde_json::to_vec(&projection).unwrap());
        println!(
            "{name} {:x} {:?} {} UTF-8 bytes",
            hash,
            elapsed,
            projection.text.len()
        );
    }
}
