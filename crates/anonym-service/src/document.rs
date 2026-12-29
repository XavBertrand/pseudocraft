//! Single local document intake. Verified native extraction and a
//! user-reviewed OCR transcription have distinct proofs and share the text pipeline.

use std::path::Path;

use anonym_core::txt::TxtError;
use sha2::{Digest, Sha256};

use crate::{DocxError, ExportError, PdfInspectionError, files, pdf, word};

pub enum Loaded {
    Review(ReviewInput),
    /// A recording, to be transcribed before anything can be reviewed.
    #[cfg(feature = "audio")]
    Audio(crate::audio::AudioInput),
    #[cfg(feature = "ocr-preview")]
    Ocr(OcrInput),
}

/// Input proven suitable for the existing pseudonymization review pipeline.
/// Fields are private so desktop callers cannot manufacture native evidence.
pub struct ReviewInput {
    pub(crate) source: files::Source,
    pub(crate) digest: [u8; 32],
    pub(crate) text: ReviewText,
}

impl ReviewInput {
    /// Admitted nature of the verified content, not the file name.
    pub fn is_txt(&self) -> bool {
        matches!(self.text, ReviewText::Txt(_))
    }

    /// A Word document is only reviewed by name.
    pub fn is_word(&self) -> bool {
        matches!(self.text, ReviewText::Word(_))
    }
}

pub(crate) enum ReviewText {
    Txt(Vec<u8>),
    Pdf(pdf::Projection),
    Word(word::Read),
}

/// Original bytes accepted for the OCR route. A broker refusal terminates it.
#[cfg(feature = "ocr-preview")]
pub struct OcrInput {
    source: files::Source,
    bytes: Vec<u8>,
    confined_only: bool,
}

/// Identity and digest of the *same* PDF snapshot that was opened for OCR.
#[cfg(feature = "ocr-preview")]
#[derive(Clone)]
pub struct OcrReviewSource {
    pub(crate) source: files::Source,
    pub(crate) digest: [u8; 32],
    pub(crate) page_count: usize,
}

#[cfg(all(feature = "native-test-support", feature = "ocr-preview"))]
impl OcrReviewSource {
    /// Bind synthetic fixture bytes without running OCR. Desktop's native
    /// workspace regression uses this test-only adapter, not its import path.
    pub fn from_test_fixture(path: &Path) -> Result<Self, files::Error> {
        let (source, bytes) = files::read_ocr_pdf_source(path)?;
        Ok(Self {
            source,
            digest: Sha256::digest(&bytes).into(),
            page_count: 1,
        })
    }
}

#[cfg(feature = "ocr-preview")]
impl OcrInput {
    pub fn open(
        self,
        assets: &Path,
    ) -> Result<crate::ocr_preview::Document, crate::ocr_preview::Error> {
        self.open_for_review(assets).map(|(document, _)| document)
    }

    pub fn open_for_review(
        self,
        assets: &Path,
    ) -> Result<(crate::ocr_preview::Document, OcrReviewSource), crate::ocr_preview::Error> {
        let digest = Sha256::digest(&self.bytes).into();
        let document = if self.confined_only {
            crate::ocr_preview::Document::open_confined_desktop_bytes(self.bytes, assets, false)?
        } else {
            crate::ocr_preview::Document::open_desktop_bytes(self.bytes, assets)?
        };
        let page_count = document.page_count();
        Ok((
            document,
            OcrReviewSource {
                source: self.source,
                digest,
                page_count,
            },
        ))
    }
}

/// Read the selected path once before classification; the same snapshot goes
/// to the verified review or the OCR preview, never both.
pub fn load(path: &Path) -> Result<Loaded, PdfInspectionError> {
    match path.extension() {
        Some(ext) if ext.eq_ignore_ascii_case("txt") => {
            let (source, bytes) = files::read_source(path).map_err(ExportError::from)?;
            // A PDF renamed as a TXT must not enter the verified text route.
            let body = bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(&bytes);
            if body.trim_ascii_start().starts_with(b"%PDF-") {
                return Err(PdfInspectionError::Refused(pdf::Refusal::InvalidPdf));
            }
            if body.contains(&0) || std::str::from_utf8(body).is_err() {
                return Err(ExportError::from(TxtError::InvalidEncoding).into());
            }
            let digest = Sha256::digest(&bytes).into();
            Ok(Loaded::Review(ReviewInput {
                source,
                digest,
                text: ReviewText::Txt(bytes),
            }))
        }
        Some(ext) if ext.eq_ignore_ascii_case("pdf") => load_pdf(path),
        #[cfg(feature = "audio")]
        Some(ext)
            if crate::audio::EXTENSIONS
                .iter()
                .any(|audio| ext.eq_ignore_ascii_case(audio)) =>
        {
            Ok(Loaded::Audio(
                crate::audio::AudioInput::open(path).map_err(ExportError::from)?,
            ))
        }
        Some(ext) if ext.eq_ignore_ascii_case("docx") => load_word(path),
        Some(ext) if ext.eq_ignore_ascii_case("doc") => {
            Err(ExportError::Word(DocxError::LegacyFormat).into())
        }
        _ => Err(ExportError::from(files::Error::UnsupportedFile).into()),
    }
}

fn load_word(path: &Path) -> Result<Loaded, PdfInspectionError> {
    let (source, bytes) = files::read_docx_source(path).map_err(|error| match error {
        files::Error::FileTooLarge => ExportError::Word(DocxError::TooLarge),
        error => error.into(),
    })?;
    let digest = Sha256::digest(&bytes).into();
    let read = word::read(bytes).map_err(ExportError::Word)?;
    Ok(Loaded::Review(ReviewInput {
        source,
        digest,
        text: ReviewText::Word(read),
    }))
}

fn load_pdf(path: &Path) -> Result<Loaded, PdfInspectionError> {
    #[cfg(feature = "ocr-preview")]
    let read = files::read_ocr_pdf_source(path);
    #[cfg(not(feature = "ocr-preview"))]
    let read = files::read_pdf_source(path);
    let (source, bytes) = read.map_err(|error| {
        if error == files::Error::FileTooLarge {
            PdfInspectionError::Refused(pdf::Refusal::InputTooLarge)
        } else {
            ExportError::from(error).into()
        }
    })?;
    if !valid_pdf_header(&bytes) {
        return Err(PdfInspectionError::Refused(pdf::Refusal::InvalidPdf));
    }
    let projection = if bytes.len() > pdf::MAX_INPUT {
        Err(pdf::Refusal::InputTooLarge)
    } else {
        pdf::extract(bytes.clone())
    };
    match projection {
        Ok(projection) => Ok(Loaded::Review(ReviewInput {
            source,
            digest: Sha256::digest(&bytes).into(),
            text: ReviewText::Pdf(projection),
        })),
        #[cfg(feature = "ocr-preview")]
        Err(reason) => {
            let confined_only = match reason {
                pdf::Refusal::InputTooLarge
                | pdf::Refusal::ImageContent { .. }
                | pdf::Refusal::UnsupportedProfile { .. }
                | pdf::Refusal::NoNativeText { .. }
                | pdf::Refusal::UnreliableMapping { .. }
                | pdf::Refusal::IncompleteExtraction { .. } => false,
                // Structural disagreement can be tested only by a separately
                // confined parser, never by relaxing native admission/exports.
                pdf::Refusal::InvalidPdf
                    if crate::ocr_preview::Document::desktop_confinement_configured() =>
                {
                    true
                }
                _ => return Err(PdfInspectionError::Refused(reason)),
            };
            Ok(Loaded::Ocr(OcrInput {
                source,
                bytes,
                confined_only,
            }))
        }
        #[cfg(not(feature = "ocr-preview"))]
        Err(reason) => Err(PdfInspectionError::Refused(reason)),
    }
}

fn valid_pdf_header(bytes: &[u8]) -> bool {
    matches!(
        bytes.get(..9),
        Some([
            b'%',
            b'P',
            b'D',
            b'F',
            b'-',
            b'1',
            b'.',
            b'0'..=b'7',
            b'\r' | b'\n'
        ]) | Some(b"%PDF-2.0\n" | b"%PDF-2.0\r")
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn review(loaded: Loaded) -> ReviewInput {
        match loaded {
            Loaded::Review(input) => input,
            #[cfg(feature = "ocr-preview")]
            Loaded::Ocr(_) => panic!("expected verified review"),
            #[cfg(feature = "audio")]
            Loaded::Audio(_) => panic!("expected verified review"),
        }
    }

    #[test]
    fn txt_keeps_exact_bytes_and_rejects_mismatched_magic() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("input.TXT");
        let text = "\u{feff}Résumé\r\n";
        fs::write(&path, text).unwrap();
        let review = review(load(&path).unwrap());
        assert!(review.is_txt());
        assert!(matches!(review.text, ReviewText::Txt(b) if b == text.as_bytes()));
        fs::write(&path, b"\xef\xbb\xbf %PDF-1.7\n").unwrap();
        assert!(matches!(
            load(&path),
            Err(PdfInspectionError::Refused(pdf::Refusal::InvalidPdf))
        ));
        fs::write(&path, b"\xff").unwrap();
        assert!(matches!(
            load(&path),
            Err(PdfInspectionError::Export(ExportError::Txt(
                TxtError::InvalidEncoding
            )))
        ));
    }

    #[test]
    fn verified_native_pdf_retains_projection() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("input.PDF");
        let native = include_bytes!("../tests/fixtures/legal.pdf");
        fs::write(&path, native).unwrap();
        let review = review(load(&path).unwrap());
        assert!(
            !review.is_txt()
                && matches!(review.text, ReviewText::Pdf(p) if !p.text.is_empty() && !p.spans.is_empty())
        );
    }

    #[test]
    fn counterfeit_pdf_and_wrong_extension_are_rejected() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("input.pdf");
        fs::write(&path, b"%PDF-9.9\n").unwrap();
        assert!(matches!(
            load(&path),
            Err(PdfInspectionError::Refused(pdf::Refusal::InvalidPdf))
        ));
        assert!(matches!(
            load(&path.with_extension("exe")),
            Err(PdfInspectionError::Export(ExportError::File(
                files::Error::UnsupportedFile
            )))
        ));
    }
    #[cfg(feature = "ocr-preview")]
    #[test]
    fn mixed_pdf_routes_to_ocr_with_the_same_snapshot() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("input.pdf");
        let bytes = include_bytes!("../../../tools/m5b-native-pdf/fixtures/mixed.pdf");
        fs::write(&path, bytes).unwrap();
        let Loaded::Ocr(ocr) = load(&path).unwrap() else {
            panic!("mixed input must not yield an exportable review")
        };
        fs::write(&path, b"changed after load").unwrap();
        assert_eq!(ocr.bytes, bytes);
    }

    #[cfg(feature = "ocr-preview")]
    #[test]
    fn native_size_limit_routes_only_under_preview_limit() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("input.pdf");
        let mut bytes = include_bytes!("../tests/fixtures/legal.pdf").to_vec();
        bytes.resize(pdf::MAX_INPUT + 1, b' ');
        fs::write(&path, bytes).unwrap();
        assert!(matches!(load(&path), Ok(Loaded::Ocr(_))));
        fs::OpenOptions::new()
            .write(true)
            .open(&path)
            .unwrap()
            .set_len(pdf::MAX_OCR_INPUT as u64 + 1)
            .unwrap();
        assert!(matches!(
            load(&path),
            Err(PdfInspectionError::Refused(pdf::Refusal::InputTooLarge))
        ));
    }
    #[cfg(feature = "ocr-preview")]
    #[test]
    fn native_invalid_pdf_cannot_use_an_in_process_fallback() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("input.pdf");
        fs::write(&path, b"%PDF-1.7\nnot a document").unwrap();
        let configured = crate::ocr_preview::Document::desktop_confinement_configured();
        match load(&path) {
            Ok(Loaded::Ocr(input)) => {
                assert!(configured && input.confined_only);
                // No verified sibling worker/DLL is available to this call.
                assert!(input.open(temp.path()).is_err());
            }
            Err(PdfInspectionError::Refused(pdf::Refusal::InvalidPdf)) => assert!(!configured),
            _ => panic!("invalid native input cannot yield a verified review"),
        }
    }

    #[cfg(feature = "ocr-preview")]
    #[test]
    fn hard_limits_do_not_trigger_secondary_parsers() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("input.pdf");
        fs::write(&path, include_bytes!("../tests/fixtures/pages-limit.pdf")).unwrap();
        assert!(matches!(
            load(&path),
            Err(PdfInspectionError::Refused(pdf::Refusal::TooManyPages))
        ));
    }
}
