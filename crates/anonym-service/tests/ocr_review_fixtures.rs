#![cfg(feature = "ocr-preview")]

use anonym_service::ocr_preview::{self, Coverage, Document, Reader, orientation::QuarterTurn};
use anonym_service::pdf::OcrPageKind;
use lopdf::{Document as Pdf, Object};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};

#[derive(Deserialize)]
struct Manifest {
    schema: u32,
    source_metadata_marker: String,
    files: Vec<Fixture>,
}

#[derive(Deserialize)]
struct Fixture {
    name: String,
    sha256: String,
    pages: Vec<Reference>,
}

#[derive(Deserialize)]
struct Reference {
    printed_reference: Vec<String>,
    native_reference: Vec<String>,
    requires_manual_transcription_or_omission_review: bool,
    handwriting_zones_top_left_normalized: Vec<[f32; 4]>,
    clockwise_raster_rotation_degrees: u16,
}

fn cases() -> (PathBuf, Manifest) {
    (
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/ocr-review"),
        serde_json::from_str(include_str!("fixtures/ocr-review/manifest.json")).unwrap(),
    )
}

fn jpeg_count(pdf: &Pdf) -> usize {
    pdf.objects
        .values()
        .filter_map(|obj| obj.as_stream().ok())
        .filter(|stream| {
            stream
                .dict
                .get(b"Subtype")
                .and_then(Object::as_name)
                .is_ok_and(|name| name == b"Image")
                && stream
                    .dict
                    .get(b"Filter")
                    .and_then(Object::as_name)
                    .is_ok_and(|name| name == b"DCTDecode")
        })
        .count()
}

#[test]
fn public_ocr_review_corpus_matches_geometry_and_entered_text_modes() {
    let (root, manifest) = cases();
    assert_eq!(manifest.schema, 1);
    assert_eq!(manifest.files.len(), 6);
    for fixture in manifest.files {
        let path = root.join(&fixture.name);
        let bytes = std::fs::read(&path).unwrap();
        assert_eq!(format!("{:x}", Sha256::digest(&bytes)), fixture.sha256);
        assert!(
            bytes
                .windows(manifest.source_metadata_marker.len())
                .any(|p| { p == manifest.source_metadata_marker.as_bytes() })
        );
        let pdf = Pdf::load_mem(&bytes).unwrap();
        assert_eq!(jpeg_count(&pdf), fixture.pages.len(), "{}", fixture.name);
        let ocr = Document::open(&path).unwrap_or_else(|e| panic!("{}: {e:?}", fixture.name));
        assert_eq!(ocr.page_count(), fixture.pages.len(), "{}", fixture.name);
        for ((page, id), spec) in pdf.get_pages().into_iter().zip(fixture.pages.iter()) {
            assert!(pdf.get_dictionary(id).unwrap().get(b"Rotate").is_err());
            assert!(!spec.printed_reference.is_empty());
            let native = pdf.extract_text(&[page]).unwrap_or_default();
            if spec.native_reference.is_empty() {
                assert!(native.trim().is_empty(), "{} page {page}", fixture.name);
            } else {
                for line in &spec.native_reference {
                    assert!(
                        native.contains(line),
                        "native text absent in {}: {line}",
                        fixture.name
                    );
                }
            }
            assert_eq!(
                spec.clockwise_raster_rotation_degrees,
                if fixture.name == "rotated.pdf" { 90 } else { 0 }
            );
            assert_eq!(
                spec.requires_manual_transcription_or_omission_review,
                matches!(fixture.name.as_str(), "signed.pdf" | "degraded.pdf")
            );
            if fixture.name == "signed.pdf" {
                assert_eq!(spec.handwriting_zones_top_left_normalized.len(), 2);
            } else {
                assert!(spec.handwriting_zones_top_left_normalized.is_empty());
            }
        }
        assert!(
            anonym_service::pdf::extract(bytes).is_err(),
            "{} cannot bypass visual verification through the native-only path",
            fixture.name
        );
    }
}

fn asset_dir(name: &str) -> PathBuf {
    std::env::var_os(name)
        .map(PathBuf::from)
        .unwrap_or_else(|| panic!("set {name} to the exact pinned local assets"))
}

fn make_reader(models: &Path, runtime: &Path) -> Reader {
    Reader::load(models, runtime).unwrap_or_else(|e| panic!("cannot load pinned local OCR: {e:?}"))
}

#[test]
#[ignore = "opt-in local render and recognition; requires pinned OCR models and ONNX Runtime"]
fn local_ocr_preview_reads_synthetic_corpus_without_using_the_native_export_path() {
    let (root, manifest) = cases();
    let mut reader = make_reader(
        &asset_dir("PSEUDOCRAFT_OCR_FIXTURE_MODELS"),
        &asset_dir("PSEUDOCRAFT_OCR_FIXTURE_RUNTIME"),
    );
    for fixture in manifest.files {
        let mut document = ocr_preview::Document::open(&root.join(&fixture.name)).unwrap();
        for (index, _) in fixture.pages.iter().enumerate() {
            let rotation = (fixture.name == "rotated.pdf").then_some(QuarterTurn::Deg90);
            let page = document
                .preview_with_rotation(&mut reader, index, rotation)
                .unwrap_or_else(|e| panic!("{} page {}: {e:?}", fixture.name, index + 1));
            assert_eq!(page.page, index);
            assert_eq!(page.page_count, fixture.pages.len());
            assert!(matches!(page.coverage, Coverage::NeedsReview));
            assert!(!page.image.is_empty());
            if fixture.name == "mixed.pdf" {
                assert_eq!(page.page_kind, OcrPageKind::Mixed);
            } else {
                assert_eq!(page.page_kind, OcrPageKind::Scanned);
            }
            if fixture.name != "degraded.pdf" {
                assert!(
                    !page.lines.is_empty(),
                    "{} page {}",
                    fixture.name,
                    index + 1
                );
            }
            if let Some(expected) = rotation {
                assert_eq!(page.orientation.applied, expected);
                assert!(page.lines.iter().any(|line| line.text.contains("Lila")));
            }
        }
    }
}
