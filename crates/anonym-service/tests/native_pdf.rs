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
    for (name, bytes) in [
        ("legal", LEGAL),
        ("columns", PROBE_NATIVE),
        ("crop", CROP),
        ("edge", PRINT),
        ("objects", OBJECTS),
        ("subset", SUBSET),
    ] {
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

const OBJECTS: &[u8] = include_bytes!("fixtures/producers/objects.pdf");
const PRINT: &[u8] = include_bytes!("fixtures/producers/edge-untagged.pdf");
const SUBSET: &[u8] = include_bytes!("fixtures/producers/subset.pdf");

#[test]
fn producer_pdf_structures() {
    let objects = extract(OBJECTS.to_vec()).unwrap();
    assert!(objects == extract(LEGAL.to_vec()).unwrap());
    let print = extract(PRINT.to_vec()).unwrap();
    assert!(print == extract(PRINT.to_vec()).unwrap());
    assert_eq!(
        print.text,
        "Cabinet fictif — Dossier de démonstration\nContrat de travail\nMme Éloïse Brumelle et Mme Lise Brumelle ont signé l’accord.\nMme Brumelle confirme la prise d’effet. Contact : elodie@example.test\nArticle 1 — Affectation et indemnité : 250 €.\nPage 1 — Exemplaire synthétique\n\nCabinet fictif — Annexe\nPièce\tObjet\tMontant\n1\tAffiche créée\t250 €\nÉlodie d’Arc-Lévy a vérifié la pièce.\nPage 2 — Exemplaire synthétique"
    );
    let subset = extract(SUBSET.to_vec()).unwrap();
    assert_eq!(
        subset.text,
        "Cabinet — Contrat signé\nÉlodie d’Arc-Lévy vérifie l’accord."
    );
    assert!(
        subset
            .spans
            .iter()
            .any(|span| matches!(span.origin, Origin::Glyph { .. })
                && &subset.text[span.start..span.end] == "fi")
    );
}

#[test]
fn unqualified_producer_exports_stay_refused() {
    assert!(matches!(
        extract(include_bytes!("fixtures/producers/edge.pdf").to_vec()),
        Err(Refusal::UnsupportedProfile { .. })
    ));
}

#[test]
fn embedded_glyph_mapping_and_compressed_structure_are_checked() {
    use lopdf::{Document, Object};
    let mut document = Document::load_mem(SUBSET).unwrap();
    let stream = document
        .objects
        .get_mut(&(8, 0))
        .and_then(|object| object.as_stream_mut().ok())
        .unwrap();
    let mut cmap = String::from_utf8(stream.get_plain_content().unwrap()).unwrap();
    assert!(cmap.contains("<00c9>"));
    cmap = cmap.replace("<00c9>", "<0045>");
    stream.set_plain_content(cmap.into_bytes());
    assert!(matches!(
        document.objects.get(&(8, 0)),
        Some(Object::Stream(_))
    ));
    let mut wrong = Vec::new();
    document.save_to(&mut wrong).unwrap();
    assert_eq!(
        extract(wrong).err(),
        Some(Refusal::UnreliableMapping { page: 0 })
    );

    let mut corrupt = OBJECTS.to_vec();
    let marker = corrupt
        .windows(9)
        .rposition(|window| window == b"endstream")
        .unwrap();
    let end = marker - usize::from(corrupt[marker - 1] == b'\n');
    corrupt[end - 1] ^= 1;
    assert_eq!(extract(corrupt).err(), Some(Refusal::InvalidPdf));
}

fn skia_table(extra: &str, first_clip_width: u32) -> Vec<u8> {
    use lopdf::{Document, Stream, dictionary};
    // Reuse the repository's synthetic, independently mapped CID font.
    let mut doc = Document::load_mem(SUBSET).unwrap();
    let tree = doc.add_object(
        dictionary! { "Type" => "StructTreeRoot", "K" => lopdf::Object::Array(vec![]) },
    );
    let root = doc.trailer.get(b"Root").unwrap().as_reference().unwrap();
    let cat = doc.get_object_mut(root).unwrap().as_dict_mut().unwrap();
    cat.set("MarkInfo", dictionary! { "Marked" => true });
    cat.set("StructTreeRoot", tree);
    let id = doc.get_pages()[&1];
    let page = doc.get_object_mut(id).unwrap().as_dict_mut().unwrap();
    page.set("StructParents", 0);
    page.set("Tabs", lopdf::Object::Name(b"S".to_vec()));

    let mut content = format!(
        "q 1 1 1 rg 0 0 600 800 re f Q\n        q 45 665 {first_clip_width} 72 re W* n /P <</MCID 0>> BDC\n        0.094 .502 .22 rg BT /F1 14 Tf 1 0 0 1 50 710 Tm\n        <0016> Tj 12 0 Td <000e> Tj 5 0 Td <0010> Tj\n        1 0 0 1 50 690 Tm <000a> Tj 10 0 Td <000d> Tj 5 0 Td <000b> Tj\n        /Span <</ActualText <FEFF200B>>> BDC 9 0 Td <0001> Tj EMC ET EMC Q\n        q 200 665 130 72 re W* n /P <</MCID 1>> BDC\n        BT /F1 14 Tf 1 0 0 1 205 710 Tm <0005> Tj 12 0 Td <0010> Tj ET EMC Q\n        45 657 m 330 657 l S\n        q 45 590 130 60 re W* n /P <</MCID 2>> BDC\n        BT /F1 14 Tf 1 0 0 1 50 625 Tm <0016> Tj ET EMC Q\n"
    );
    content.push_str(extra);
    let stream = doc.add_object(Stream::new(dictionary! {}, content.into_bytes()));
    doc.get_object_mut(id)
        .unwrap()
        .as_dict_mut()
        .unwrap()
        .set("Contents", stream);
    let mut data = Vec::new();
    doc.save_to(&mut data).unwrap();
    data
}

#[test]
fn skia_text_tables_keep_wrapped_words_and_cell_order() {
    let result = extract(skia_table("", 130)).unwrap();
    assert_eq!(result.text, "Élodie\tCo\nÉ");
    assert!(
        result
            .warnings
            .contains(&Warning::InferredTable { page: 0 })
    );
    assert!(
        result
            .spans
            .iter()
            .any(|span| span.origin == Origin::CellBreak)
    );
}

#[test]
fn skia_profile_refuses_clipped_text_replacement_and_overpaint() {
    assert_eq!(
        extract(skia_table("", 8)).err(),
        Some(Refusal::IncompleteExtraction { page: 0 })
    );
    for extra in [
        "/Span <</ActualText (Remplacement)>> BDC EMC",
        "1 1 1 rg 0 0 600 800 re f",
        "/P <</MCID 8>> BDC",
    ] {
        assert_eq!(
            extract(skia_table(extra, 130)).err(),
            Some(Refusal::UnsupportedProfile { page: Some(0) })
        );
    }
    assert_eq!(
        extract(skia_table("45 713 m 80 713 l S", 130)).err(),
        Some(Refusal::IncompleteExtraction { page: 0 })
    );
}

const WRITER: &[u8] = include_bytes!("fixtures/producers/writer.pdf");
const WRITER_DOCX: &[u8] = include_bytes!("fixtures/producers/writer-docx.pdf");
// Authored from contrat.html, including the table structure (not obtained from a PDF extractor).
const WRITER_EXPECTED: &str = concat!(
    "Cabinet fictif — Dossier de démonstration\n",
    "Contrat de travail\n",
    "Mme Éloïse Brumelle et Mme Lise Brumelle ont signé l’accord.\n",
    "Mme Brumelle confirme la prise d’effet. Contact : elodie@example.test\n",
    "Article 1 — Affectation et indemnité : 250 €.\n",
    "Page 1 — Exemplaire synthétique\n\n",
    "Cabinet fictif — Annexe\n",
    "Pièce\tObjet\tMontant\n",
    "1\tAffiche créée\t250 €\n",
    "Élodie d’Arc-Lévy a vérifié la pièce.\n",
    "Page 2 — Exemplaire synthétique",
);

#[test]
fn remapped_simple_fonts_keep_the_authored_text_and_table() {
    let result = extract(WRITER.to_vec()).unwrap();
    assert_eq!(result.text, WRITER_EXPECTED);
    assert_eq!(
        result
            .spans
            .iter()
            .filter(|s| s.origin == Origin::CellBreak)
            .count(),
        4
    );
    assert!(
        result
            .warnings
            .contains(&Warning::InferredTable { page: 1 })
    );
    let wrapped = extract(WRITER_DOCX.to_vec()).unwrap();
    assert_eq!(wrapped.text, WRITER_EXPECTED);
    assert!(
        wrapped
            .warnings
            .contains(&Warning::InferredCellWrap { page: 1 })
    );
    assert!(
        !result
            .warnings
            .contains(&Warning::InferredCellWrap { page: 1 })
    );
    assert_eq!(
        wrapped
            .spans
            .iter()
            .filter(|s| s.origin == Origin::CellBreak)
            .count(),
        4
    );
    // Geometry still identifies the two physical lines across the inferred space.
    let cell = wrapped.text.find("Affiche créée").unwrap();
    let glyph_y = |offset| {
        let span = wrapped.spans.iter().find(|s| s.start == offset).unwrap();
        let Origin::Glyph { quad } = span.origin else {
            panic!("glyph required")
        };
        quad[0][1]
    };
    assert!(glyph_y(cell + "Affiche ".len()) - glyph_y(cell) > 10.0);
}

#[test]
fn producer_metadata_is_inert_but_font_claims_and_document_actions_are_checked() {
    use lopdf::{Document, Object, dictionary};

    fn save(doc: &mut Document) -> Vec<u8> {
        let mut bytes = Vec::new();
        doc.save_to(&mut bytes).unwrap();
        bytes
    }

    let mut doc = Document::load_mem(WRITER).unwrap();
    let info = doc.trailer.get(b"Info").unwrap().as_reference().unwrap();
    doc.get_object_mut(info)
        .unwrap()
        .as_dict_mut()
        .unwrap()
        .set("Producer", Object::string_literal("unknown producer"));
    assert_eq!(extract(save(&mut doc)).unwrap().text, WRITER_EXPECTED);

    let mut wrong = Document::load_mem(WRITER).unwrap();
    let font = wrong.get_dictionary((17, 0)).unwrap();
    let id = font.get(b"ToUnicode").unwrap().as_reference().unwrap();
    let cmap = wrong.get_object_mut(id).unwrap().as_stream_mut().unwrap();
    let bytes = cmap.get_plain_content().unwrap();
    let text = String::from_utf8(bytes).unwrap();
    assert!(text.contains("<01> <0043>"));
    cmap.set_plain_content(text.replace("<01> <0043>", "<01> <0042>").into_bytes());
    assert_eq!(
        extract(save(&mut wrong)).err(),
        Some(Refusal::UnreliableMapping { page: 0 })
    );

    let mut active = Document::load_mem(WRITER).unwrap();
    let root = active.trailer.get(b"Root").unwrap().as_reference().unwrap();
    active
        .get_object_mut(root)
        .unwrap()
        .as_dict_mut()
        .unwrap()
        .set("OpenAction", dictionary! { "S" => "Named", "N" => "Print" });
    assert_eq!(
        extract(save(&mut active)).err(),
        Some(Refusal::UnsupportedProfile { page: None })
    );
}

const LINEAR_STREAM: &[u8] = include_bytes!("fixtures/linearized/legal-stream.pdf");
const LINEAR_TABLE: &[u8] = include_bytes!("fixtures/linearized/legal-table.pdf");

#[test]
fn linearized_pdf_sections_keep_the_exact_legal_projection() {
    let expected = extract(LEGAL.to_vec()).unwrap();
    for input in [LINEAR_STREAM, LINEAR_TABLE] {
        assert!(extract(input.to_vec()).unwrap() == expected);
    }
}

#[test]
fn linearized_pdf_with_inconsistent_sections_never_enters_review() {
    fn replace(input: &[u8], from: &[u8], to: &[u8]) -> Vec<u8> {
        assert_eq!(from.len(), to.len());
        let at = input.windows(from.len()).position(|w| w == from).unwrap();
        let mut bytes = input.to_vec();
        bytes[at..at + to.len()].copy_from_slice(to);
        bytes
    }
    for (from, to) in [
        (b"/Prev 2803".as_slice(), b"/Prev 0216".as_slice()), // Reject a cycle.
        (b"/Prev 2803", b"/Prev 2500"),                       // Reject a non-index target.
        (b"xref\n4 7\n", b"xref\n3 7\n"), // Reject overlapping numbered sections.
        (b"/N 2 /T", b"/N 1 /T"),         // Reject a contradiction in the page inventory.
        (b"/L 3009", b"/L 3008"),         // Reject stale linearization metadata.
        (b"/Size 4 /ID", b"/Size 4 /AA"), // Reject an unqualified trailer key.
        (
            b"/Prev 2803                  /ID",
            b"/Prev 2803 /Prev 2803       /ID",
        ), // Reject duplicates.
    ] {
        assert!(extract(replace(LINEAR_TABLE, from, to)).is_err());
    }
}

fn standard_font_document(suffix: &[u8], width: i64) -> lopdf::Document {
    use flate2::{Compression, write::ZlibEncoder};
    use lopdf::{Document, Object, Stream, dictionary, xref::XrefType};
    use std::io::Write;

    let mut doc = Document::with_version("1.4");
    doc.reference_table.cross_reference_type = XrefType::CrossReferenceTable;
    let pages = doc.new_object_id();
    let mut zlib = ZlibEncoder::new(Vec::new(), Compression::default());
    zlib.write_all(b"BT /F1 1 Tf 12 0 0 12 50 700 Tm (AA) Tj ET")
        .unwrap();
    let mut payload = zlib.finish().unwrap();
    payload.extend_from_slice(suffix);
    let stream = doc.add_object(Stream::new(
        dictionary! { "Filter" => "FlateDecode" },
        payload,
    ));
    let metadata = doc.add_object(Stream::new(
        dictionary! { "Type" => "Metadata", "Subtype" => "XML" },
        b"<test>Never include metadata in the projection</test>".to_vec(),
    ));
    let font = doc.add_object(dictionary! {
        "Type" => "Font", "Subtype" => "TrueType", "BaseFont" => "TimesNewRomanPSMT",
        "Encoding" => "WinAnsiEncoding", "FirstChar" => 65, "LastChar" => 65,
        "Widths" => vec![Object::Integer(width)],
        "FontDescriptor" => dictionary! { "Type" => "FontDescriptor", "FontName" => "TimesNewRomanPSMT",
           "Flags" => 34, "FontBBox" => vec![0.into(), 0.into(), 1000.into(), 1000.into()],
           "Ascent" => 891, "Descent" => -216, "ItalicAngle" => 0, "CapHeight" => 662, "StemV" => 80 }
    });
    let page = doc.add_object(dictionary! {
        "Type" => "Page", "Parent" => pages, "Contents" => stream,
        "MediaBox" => vec![0.into(), 0.into(), 612.into(), 792.into()],
        "Resources" => dictionary! { "Font" => dictionary! { "F1" => font } },
    });
    doc.set_object(
        pages,
        dictionary! {"Type" => "Pages", "Count" => 1,
        "Kids" => vec![Object::Reference(page)]},
    );
    let catalog = doc.add_object(dictionary! {
        "Type" => "Catalog", "Pages" => pages, "Metadata" => metadata, "PageLayout" => "OneColumn",
        "PageLabels" => dictionary! { "Nums" => vec![0.into(), Object::Dictionary(dictionary! { "S" => "D" })] },
    });
    doc.trailer.set("Root", catalog);
    doc
}

#[test]
fn admits_passive_catalog_fields_without_copying_metadata_or_accepting_active_objects() {
    use lopdf::dictionary;
    fn save(doc: &mut lopdf::Document) -> Vec<u8> {
        let mut data = Vec::new();
        doc.save_to(&mut data).unwrap();
        data
    }
    let mut sample = standard_font_document(b"\n", 722);
    let extracted = extract(save(&mut sample)).unwrap();
    assert_eq!(extracted.text, "AA");
    assert!(
        extracted
            .warnings
            .contains(&Warning::StandardFontSubstitution { page: 0 })
    );
    let root = sample.trailer.get(b"Root").unwrap().as_reference().unwrap();
    for (key, value) in [
        ("Names", dictionary! { "EmbeddedFiles" => dictionary! {} }),
        (
            "OpenAction",
            dictionary! { "S" => "Named", "N" => "NextPage" },
        ),
        (
            "PageLabels",
            dictionary! { "Kids" => Vec::<lopdf::Object>::new() },
        ),
    ] {
        let mut input = sample.clone();
        input
            .get_object_mut(root)
            .unwrap()
            .as_dict_mut()
            .unwrap()
            .set(key, value);
        assert!(extract(save(&mut input)).is_err());
    }
}

#[test]
fn accepts_bounded_catalogue_version_without_changing_the_verified_projection() {
    fn save(doc: &mut lopdf::Document) -> Vec<u8> {
        let mut bytes = Vec::new();
        doc.save_to(&mut bytes).unwrap();
        bytes
    }
    let mut baseline = standard_font_document(b"\n", 722);
    let expected = extract(save(&mut baseline)).unwrap();
    let root = baseline
        .trailer
        .get(b"Root")
        .unwrap()
        .as_reference()
        .unwrap();
    let with_version = |header: &str, version: lopdf::Object| {
        let mut doc = baseline.clone();
        doc.version = header.to_string();
        doc.get_object_mut(root)
            .unwrap()
            .as_dict_mut()
            .unwrap()
            .set("Version", version);
        doc
    };
    let v14 = || lopdf::Object::Name(b"1.4".to_vec());
    let tempfile = tempfile::tempdir().unwrap();
    let path = tempfile.path().join("catalogue-version.pdf");
    for header in ["1.3", "1.4"] {
        let bytes = save(&mut with_version(header, v14()));
        std::fs::write(&path, &bytes).unwrap();
        assert!(matches!(
            anonym_service::document::load(&path),
            Ok(anonym_service::document::Loaded::Review(_))
        ));
        let actual = extract(bytes).unwrap();
        assert!(actual == expected, "projection changed for header {header}");
    }
    for (header, version) in [
        ("1.5", v14()),
        ("2.0", v14()),
        ("1.4", lopdf::Object::Name(b"1.5".to_vec())),
        ("1.4", lopdf::Object::string_literal("1.4")),
        ("1.4", lopdf::Object::Null),
    ] {
        assert_eq!(
            extract(save(&mut with_version(header, version))).err(),
            Some(Refusal::UnsupportedProfile { page: None })
        );
    }
    let mut indirect = with_version("1.4", v14());
    let version = indirect.add_object(v14());
    indirect
        .get_object_mut(root)
        .unwrap()
        .as_dict_mut()
        .unwrap()
        .set("Version", lopdf::Object::Reference(version));
    assert_eq!(
        extract(save(&mut indirect)).err(),
        Some(Refusal::UnsupportedProfile { page: None })
    );
    assert_eq!(
        extract(save(&mut with_version("9.0", v14()))).err(),
        Some(Refusal::InvalidPdf)
    );
    let mut bounded = with_version("1.4", v14());
    bounded
        .get_object_mut(root)
        .unwrap()
        .as_dict_mut()
        .unwrap()
        .set("PageLayout", "UnknownLayout");
    assert_eq!(
        extract(save(&mut bounded)).err(),
        Some(Refusal::UnsupportedProfile { page: None })
    );

    let mut large = save(&mut with_version("1.4", v14()));
    large.resize(MAX_INPUT + 1, b' ');
    assert_eq!(extract(large).err(), Some(Refusal::InputTooLarge));
}

#[test]
fn standard_font_profile_refuses_wrong_widths_and_non_eol_padding() {
    fn save(mut doc: lopdf::Document) -> Vec<u8> {
        let mut data = Vec::new();
        doc.save_to(&mut data).unwrap();
        data
    }
    assert_eq!(
        extract(save(standard_font_document(b"", 721))).err(),
        Some(Refusal::UnreliableMapping { page: 0 }),
    );
    for suffix in [b"\n\n".as_slice(), b"X".as_slice()] {
        assert_eq!(
            extract(save(standard_font_document(suffix, 722))).err(),
            Some(Refusal::InvalidPdf),
        );
    }
}

const EXTRA_RULES: &str = "
    45 605 m 330 605 l S
    45 737 m 330 737 l S
    45 605 m 45 737 l S
    180 605 m 180 737 l S
    330 605 m 330 737 l S
";

#[test]
fn skia_ruled_geometry_groups_the_native_text_without_changing_projection() {
    use anonym_service::document_geometry::{CellContent, Document};
    let projection = extract(skia_table(EXTRA_RULES, 130)).unwrap();
    let baseline = extract(skia_table("", 130)).unwrap();
    assert_eq!(projection.text, baseline.text);
    assert_eq!(projection.spans, baseline.spans);
    assert_eq!(projection.warnings, baseline.warnings);
    assert_eq!(
        serde_json::to_value(&projection).unwrap(),
        serde_json::to_value(&baseline).unwrap()
    );
    let geometry = Document::from_pdfcraft(&projection).unwrap();
    assert!(geometry.matches("Élodie\tCo\nÉ"));
    let [table] = geometry.pages()[0].tables.as_slice() else {
        panic!("one grid expected");
    };
    assert_eq!((table.rows, table.columns), (2, 2));
    let fragments: Vec<_> = table
        .cells
        .iter()
        .map(|c| match &c.content {
            CellContent::Elements(ids) => ids
                .iter()
                .map(|&i| {
                    let bytes = geometry.elements()[i].bytes;
                    &projection.text[bytes.start..bytes.end]
                })
                .collect(),
            CellContent::Empty => String::new(),
            CellContent::Uncertain => panic!("all native text is accounted for in this fixture"),
        })
        .collect();
    assert_eq!(fragments, ["Élodie", "Co", "É", ""]);
}

#[test]
fn an_unproved_rule_or_alignment_never_promotes_a_native_table() {
    use anonym_service::document_geometry::{Anomaly, Document};
    let white = EXTRA_RULES.replace(
        "180 605 m 180 737 l S",
        "q 1 1 1 RG 180 605 m 180 737 l S Q",
    );
    let broken = EXTRA_RULES.replace(
        "180 605 m 180 737 l S",
        "180 605 m 180 645 l S 180 648 m 180 737 l S",
    );
    for extra in ["", white.as_str(), broken.as_str()] {
        let projection = extract(skia_table(extra, 130)).unwrap();
        let geometry = Document::from_pdfcraft(&projection).unwrap();
        assert_eq!(projection.text, "Élodie\tCo\nÉ");
        assert!(geometry.pages()[0].tables.is_empty());
        assert!(
            geometry.pages()[0]
                .anomalies
                .contains(&Anomaly::LayoutUnverified)
        );
    }
}

/// Two amounts of neighbouring columns are never written as one, even when the
/// page holds no space between them.
#[test]
fn neighbouring_columns_are_never_glued() {
    let found = extract(include_bytes!("fixtures/payslips/browser-no-rules.pdf").to_vec()).unwrap();
    for glued in [
        "151,6714,8300",
        "8,0018,5375",
        "6,800165,04",
        "TauxRetenue",
        "GainPatronal",
    ] {
        assert!(!found.text.contains(glued), "{glued}: {}", found.text);
    }
    assert!(found.text.contains("151,67 14,8300"), "{}", found.text);
    // A word painted in several pieces is still one word.
    let legal = extract(include_bytes!("fixtures/legal.pdf").to_vec()).unwrap();
    assert!(legal.text.contains("Élodie d’Arc-Lévy"), "{}", legal.text);
}

/// Letters set apart by a regular spacing are one word; amounts of
/// neighbouring columns stay apart.
#[test]
fn letter_spacing_does_not_cut_words() {
    let found = extract(include_bytes!("fixtures/letter-spaced.pdf").to_vec()).unwrap();
    for line in [
        "DUPONT VIREVAL",
        "ZÉLIE QUORVAN",
        "Monsieur LE PREFET",
        "DU LAC",
        "Le texte justifié écarte les mots et les lettres",
        "151,67 14,8300 24,50",
        "NET PAYE",
        "2 180,93 99,03",
    ] {
        assert!(found.text.contains(line), "{line}: {}", found.text);
    }
}
