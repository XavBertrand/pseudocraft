#![cfg(feature = "ocr-preview")]

use anonym_service::{ocr_preview, pdf};
use lopdf::{Document, Object, Stream, dictionary, xref::XrefType};

fn scan(jpeg_w: i64, operations: &[u8], oversized: bool, annotate: bool) -> Vec<u8> {
    let mut doc = Document::with_version("1.4");
    doc.reference_table.cross_reference_type = XrefType::CrossReferenceTable;
    let pages = doc.new_object_id();
    let mut jpeg = Vec::new();
    image::codecs::jpeg::JpegEncoder::new(&mut jpeg)
        .encode(&[240; 64], 8, 8, image::ColorType::L8.into())
        .unwrap();
    let image = doc.add_object(Stream::new(
        dictionary! {
            "Type" => "XObject", "Subtype" => "Image", "BitsPerComponent" => 8,
            "ColorSpace" => "DeviceGray", "Filter" => "DCTDecode", "Width" => jpeg_w, "Height" => 8
        },
        jpeg,
    ));
    let stream = doc.add_object(Stream::new(dictionary! {}, operations.to_vec()));
    let mut page = dictionary! {
        "Type" => "Page", "Parent" => pages, "Contents" => stream,
        "MediaBox" => vec![0.into(), 0.into(), (if oversized { 1500 } else { 360 }).into(), 360.into()],
        "Resources" => dictionary! { "XObject" => dictionary! { "Scan" => image } },
    };
    if annotate {
        page.set("Annots", Object::Array(Vec::new()));
    }
    let page = doc.add_object(page);
    doc.set_object(
        pages,
        dictionary! {"Type" => "Pages", "Count" => 1, "Kids" => vec![Object::Reference(page)]},
    );
    let catalog = doc.add_object(dictionary! {"Type" => "Catalog", "Pages" => pages});
    doc.trailer.set("Root", catalog);
    let mut bytes = Vec::new();
    doc.save_to(&mut bytes).unwrap();
    bytes
}

const CONTENT: &[u8] = b"q 360 0 0 360 0 0 cm /Scan Do Q";

fn previewable(bytes: &[u8]) -> bool {
    let dir = tempfile::tempdir().unwrap();
    let pdf = dir.path().join("test.pdf");
    std::fs::write(&pdf, bytes).unwrap();
    ocr_preview::Document::open(&pdf).is_ok()
}

#[test]
fn jpeg_scan_has_preview_but_remains_outside_native_import() {
    let bytes = scan(8, CONTENT, false, false);
    assert!(previewable(&bytes));
    assert!(matches!(
        pdf::extract(bytes),
        Err(pdf::Refusal::ImageContent { page: 0 })
    ));
}

#[test]
fn preview_preflight_rejects_mismatched_images_unsupported_layers_and_oversize() {
    let hidden = b"q 360 0 0 360 0 0 cm /Scan Do Q q 0.1 0 0 0.1 0 0 cm /Scan Do Q";
    for bytes in [
        scan(12, CONTENT, false, false),
        scan(8, CONTENT, true, false),
        scan(8, CONTENT, false, true),
        scan(8, hidden, false, false),
    ] {
        assert!(!previewable(&bytes));
    }
}
