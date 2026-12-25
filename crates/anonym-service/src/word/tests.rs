use super::{fixtures::*, *};
use crate::{ExportError, PdfInspectionError, document, files};
use std::{fs, time::Duration};

fn load(name: &str, bytes: &[u8]) -> Result<document::Loaded, PdfInspectionError> {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join(name);
    fs::write(&path, bytes).unwrap();
    document::load(&path)
}

fn refused(name: &str, bytes: &[u8]) -> ExportError {
    match load(name, bytes) {
        Err(PdfInspectionError::Export(error)) => error,
        Err(other) => panic!("{other:?}"),
        Ok(_) => panic!("{name} was accepted"),
    }
}

#[test]
fn a_word_document_is_admitted_by_its_content() {
    let body = paragraph("Audience de Zyrelle Vorzan.") + &paragraph("Seconde ligne.");
    #[allow(irrefutable_let_patterns)]
    let document::Loaded::Review(input) = load("piece.DOCX", &docx(&body)).unwrap() else {
        panic!("a Word document is reviewed directly")
    };
    assert!(input.is_word() && !input.is_txt());
}

#[test]
fn each_refusal_has_its_own_reason_and_no_document_text() {
    let secret = "Zyrelle Vorzan";
    let good = docx(&paragraph(secret));
    let macros = package(
        &paragraph(secret),
        &[(
            "vbaProject.bin",
            "application/vnd.ms-office.vbaProject",
            "vbaProject",
            secret,
        )],
    );
    let mut legacy = vec![0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1];
    legacy.resize(1024, 0);
    let mut encrypted = legacy.clone();
    encrypted.extend("EncryptedPackage".encode_utf16().flat_map(u16::to_le_bytes));
    let huge = docx(&paragraph(&"a ".repeat(700_000)));
    let cases: &[(&str, &[u8], DocxError)] = &[
        ("a.docx", &legacy, DocxError::LegacyFormat),
        ("a.doc", &legacy, DocxError::LegacyFormat),
        ("a.docx", &encrypted, DocxError::Encrypted),
        ("a.docx", &macros, DocxError::Macros),
        ("a.docx", &good[..good.len() / 2], DocxError::Damaged),
        ("a.docx", secret.as_bytes(), DocxError::NotDocx),
        ("a.docx", b"%PDF-1.7\n", DocxError::NotDocx),
        ("a.docx", &huge, DocxError::TooLarge),
    ];
    for (name, bytes, reason) in cases {
        let error = refused(name, bytes);
        assert_eq!(error, ExportError::Word(*reason), "{name}");
        assert!(!format!("{error} {error:?}").contains("Zyrelle"));
    }
    assert_eq!(
        refused("a.docx", &vec![0; anonym_docx::MAX_FILE_BYTES + 1]),
        ExportError::Word(DocxError::TooLarge)
    );
    // Renamed as text, it does not enter the text route.
    assert!(matches!(
        load("a.txt", &good),
        Err(PdfInspectionError::Export(ExportError::Txt(_)))
    ));
    assert_eq!(
        refused("a.docm", &good),
        ExportError::File(files::Error::UnsupportedFile)
    );
}

#[test]
fn a_reader_which_panics_or_stalls_is_a_refusal() {
    let done = bounded(Duration::from_secs(5), || Ok::<_, DocxError>(1));
    assert_eq!(done, Ok(1));
    let panicked = bounded(Duration::from_secs(5), || -> Result<(), DocxError> {
        panic!("invented")
    });
    assert_eq!(panicked, Err(DocxError::Damaged));
    let stalled = bounded(Duration::from_millis(20), || {
        std::thread::sleep(Duration::from_secs(5));
        Ok::<_, DocxError>(())
    });
    assert_eq!(stalled, Err(DocxError::TooLarge));
}
