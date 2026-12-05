//! A per-import ledger of the exact source pages offered for transcription.
use anonym_service::{
    MAX_OCR_REVIEW_TEXT, OcrReviewedPage, document::OcrReviewSource, ocr_preview,
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use tauri::AppHandle;

use super::{
    Error, ModelStatus, State, exclusive,
    workspace::{Review, Selection},
};

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Preview {
    session_id: u32,
    page_version: u32,
    #[serde(flatten)]
    page: ocr_preview::Page,
}

pub(super) struct OcrSession {
    pub selection: Selection,
    pub id: u32,
    pub revision: String,
    pub source: ocr_preview::Document,
    pub reader: ocr_preview::Reader,
    original: OcrReviewSource,
    ledger: PageLedger,
}

impl OcrSession {
    pub fn new(
        selection: Selection,
        id: u32,
        revision: String,
        original: OcrReviewSource,
        source: ocr_preview::Document,
        reader: ocr_preview::Reader,
    ) -> Self {
        let ledger = PageLedger {
            pages: vec![None; source.page_count()],
            version: 0,
        };
        Self {
            selection,
            id,
            revision,
            source,
            reader,
            original,
            ledger,
        }
    }

    pub fn preview(
        &mut self,
        index: usize,
        rotation: Option<u16>,
        reset: bool,
    ) -> Result<Preview, Error> {
        if rotation.is_some() && reset {
            return Err(Error::InvalidSelection);
        }
        let previous = self
            .ledger
            .pages
            .get(index)
            .ok_or(Error::InvalidSelection)?;
        let manual = if reset {
            None
        } else {
            rotation.or(previous.and_then(|stamp| stamp.manual))
        };
        let page = self.source.preview_with_rotation(
            &mut self.reader,
            index,
            manual
                .map(ocr_preview::orientation::QuarterTurn::try_from)
                .transpose()
                .map_err(|_| Error::InvalidSelection)?,
        )?;
        let mut fingerprint = Sha256::new();
        // Keep only a digest, not a document's worth of images in the session.
        fingerprint.update(page.image.as_bytes());
        fingerprint.update(
            serde_json::to_vec(&(
                &page.lines,
                &page.coverage,
                &page.notices,
                &page.orientation,
                &page.structure,
                &page.pdf_crop,
                page.pdf_rotation,
            ))
            .map_err(|_| Error::ProcessingFailed)?,
        );
        let version = self.ledger.visit(
            index,
            fingerprint.finalize().into(),
            manual,
            !page.image.is_empty(),
        )?;
        Ok(Preview {
            session_id: self.id,
            page_version: version,
            page,
        })
    }
}

#[derive(Clone, Copy)]
struct PageStamp {
    version: u32,
    fingerprint: [u8; 32],
    manual: Option<u16>,
    has_image: bool,
}

struct PageLedger {
    pages: Vec<Option<PageStamp>>,
    version: u32,
}

impl PageLedger {
    fn visit(
        &mut self,
        index: usize,
        fingerprint: [u8; 32],
        manual: Option<u16>,
        has_image: bool,
    ) -> Result<u32, Error> {
        let page = self.pages.get_mut(index).ok_or(Error::InvalidSelection)?;
        if let Some(stamp) = page
            .as_ref()
            .filter(|s| s.fingerprint == fingerprint && s.manual == manual)
        {
            return Ok(stamp.version);
        }
        self.version = self.version.checked_add(1).ok_or(Error::ReviewExpired)?;
        *page = Some(PageStamp {
            version: self.version,
            fingerprint,
            manual,
            has_image,
        });
        Ok(self.version)
    }

    fn approve(&self, pages: Vec<PageApproval>) -> Result<Vec<OcrReviewedPage>, Error> {
        if pages.is_empty() || pages.len() != self.pages.len() {
            return Err(Error::OcrUnresolved);
        }
        let mut text_size = 0usize;
        let mut sorted = Vec::with_capacity(pages.len());
        sorted.resize_with(pages.len(), || None);
        let mut transcribed = false;
        for page in pages {
            let slot = sorted.get_mut(page.page).ok_or(Error::InvalidReview)?;
            if slot.is_some() {
                return Err(Error::InvalidReview);
            }
            let actual = self.pages[page.page].ok_or(Error::OcrUnresolved)?;
            if page.page_version != actual.version {
                return Err(Error::ReviewExpired);
            }
            text_size = text_size.saturating_add(page.text.len());
            if text_size > MAX_OCR_REVIEW_TEXT {
                return Err(Error::TextTooLarge);
            }
            *slot = Some(match page.resolution {
                Resolution::Transcribed if actual.has_image && !page.text.trim().is_empty() => {
                    transcribed = true;
                    OcrReviewedPage::Transcribed(page.text)
                }
                Resolution::Omitted if page.text.is_empty() => OcrReviewedPage::Omitted,
                _ => return Err(Error::OcrUnresolved),
            });
        }
        if !transcribed {
            return Err(Error::OcrUnresolved);
        }
        sorted
            .into_iter()
            .map(|page| page.ok_or(Error::OcrUnresolved))
            .collect()
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct PageApproval {
    page: usize,
    page_version: u32,
    text: String,
    resolution: Resolution,
}

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Resolution {
    /// The user explicitly compared the whole visible page and resolved uncertainties.
    Transcribed,
    /// The user explicitly did not transcribe this page; only a neutral marker survives.
    Omitted,
}

#[tauri::command]
pub(super) async fn approve_ocr_review(
    app: AppHandle,
    selection: Selection,
    session_id: u32,
    pages: Vec<PageApproval>,
) -> Result<Review, Error> {
    exclusive(app, move |state: &State| {
        let inspection = state.workspace()?.import_revision(&selection)?;
        let revision = inspection.revision_id().to_owned();
        let mut current = state.ocr.lock().map_err(|_| Error::ProcessingFailed)?;
        let session = current
            .as_ref()
            .filter(|s| s.selection == selection && s.id == session_id)
            .ok_or(Error::ReviewExpired)?;
        if session.revision != revision {
            return Err(Error::StaleRevision);
        }
        let pages = session.ledger.approve(pages)?;
        match state.status() {
            ModelStatus::Idle => state.prepare_model()?,
            ModelStatus::Failed { error } => return Err(error),
            ModelStatus::Loading | ModelStatus::Downloading { .. } => {
                return Err(Error::ModelLoading);
            }
            ModelStatus::Ready => {}
        }
        let model = state.model.get().ok_or(Error::ModelLoading)?;
        let draft = {
            let mut model = model.lock().map_err(|_| Error::InferenceFailed)?;
            inspection.inspect_ocr(session.original.clone(), pages, &mut *model)?
        };
        let review = state.workspace()?.begin(&selection, revision, draft)?;
        current.take();
        Ok(review)
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ledger() -> PageLedger {
        PageLedger {
            pages: vec![None; 2],
            version: 0,
        }
    }

    fn page(page: usize, page_version: u32, text: &str, resolution: Resolution) -> PageApproval {
        PageApproval {
            page,
            page_version,
            text: text.into(),
            resolution,
        }
    }

    #[test]
    fn requires_each_visited_page_once_and_preserves_order() {
        let mut ledger = ledger();
        let x = ledger.visit(0, [0; 32], None, true).unwrap();
        assert!(matches!(
            ledger.approve(vec![
                page(0, x, "one", Resolution::Transcribed),
                page(1, x, "two", Resolution::Transcribed),
            ]),
            Err(Error::OcrUnresolved)
        ));
        let y = ledger.visit(1, [1; 32], None, true).unwrap();
        assert!(matches!(
            ledger.approve(vec![
                page(0, x, "one", Resolution::Transcribed),
                page(0, x, "two", Resolution::Transcribed),
            ]),
            Err(Error::InvalidReview)
        ));
        let approved = ledger
            .approve(vec![
                page(1, y, "two", Resolution::Transcribed),
                page(0, x, "one corrected", Resolution::Transcribed),
            ])
            .unwrap();
        assert!(matches!(&approved[0], OcrReviewedPage::Transcribed(t) if t == "one corrected"));
    }

    #[test]
    fn rejects_stale_rotation_and_requires_deliberate_omission() {
        let mut ledger = ledger();
        let x = ledger.visit(0, [0; 32], None, true).unwrap();
        assert_eq!(ledger.visit(0, [0; 32], None, true).unwrap(), x);
        let new = ledger.visit(0, [0; 32], Some(90), true).unwrap();
        let y = ledger.visit(1, [1; 32], None, false).unwrap();
        assert!(matches!(
            ledger.approve(vec![
                page(0, x, "stale", Resolution::Transcribed),
                page(1, y, "", Resolution::Omitted),
            ]),
            Err(Error::ReviewExpired)
        ));
        assert!(matches!(
            ledger.approve(vec![
                page(0, new, "updated", Resolution::Transcribed),
                page(1, y, "invented without image", Resolution::Transcribed),
            ]),
            Err(Error::OcrUnresolved)
        ));
        assert!(
            ledger
                .approve(vec![
                    page(0, new, "updated", Resolution::Transcribed),
                    page(1, y, "", Resolution::Omitted),
                ])
                .is_ok()
        );
    }
}
