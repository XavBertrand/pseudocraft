//! A per-import ledger of the exact source pages offered for transcription.
use anonym_service::{
    MAX_OCR_REVIEW_TEXT, OcrReviewedPage,
    document::OcrReviewSource,
    document_geometry::{Frame, GeneratedPage},
    ocr_preview,
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use tauri::AppHandle;

use super::{
    Error, State, exclusive,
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
        let page = render(&mut self.source, &mut self.reader, index, manual)?;
        let version =
            self.ledger
                .visit(index, fingerprint(&page)?, manual, !page.image.is_empty())?;
        if let Some(stamp) = &mut self.ledger.pages[index] {
            stamp.frame = Frame::from(&page.evidence);
        }
        Ok(Preview {
            session_id: self.id,
            page_version: version,
            page,
        })
    }
}

fn render(
    source: &mut ocr_preview::Document,
    reader: &mut ocr_preview::Reader,
    index: usize,
    manual: Option<u16>,
) -> Result<ocr_preview::Page, Error> {
    Ok(source.preview_with_rotation(
        reader,
        index,
        manual
            .map(ocr_preview::orientation::QuarterTurn::try_from)
            .transpose()
            .map_err(|_| Error::InvalidSelection)?,
    )?)
}

fn fingerprint(page: &ocr_preview::Page) -> Result<[u8; 32], Error> {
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
    Ok(fingerprint.finalize().into())
}

const UNREADABLE: &str = "[PASSAGE ILLISIBLE NON TRANSCRIT]";

fn generated_text(page: &ocr_preview::Page) -> Result<String, Error> {
    use ocr_preview::structure::{Coverage, Notice};
    let blocked = Error::OcrPageBlocked { page: page.page };
    if page.requires_transcription_override() {
        return Err(blocked);
    }
    if page.structure.coverage == Coverage::VerifiedNative {
        // The canonical projection can carry structure (e.g. tabs in a
        // verified table) not reconstructed by joining the visible lines.
        return if page.structure.text.trim().is_empty() {
            Err(blocked)
        } else {
            Ok(page.structure.text.clone())
        };
    }
    let has_text = page.lines.iter().any(|line| !line.text.trim().is_empty());
    if !has_text {
        return Err(blocked);
    }
    let mut lines: Vec<&str> = page
        .lines
        .iter()
        .map(|line| {
            if line.text.trim().is_empty() {
                UNREADABLE
            } else {
                &line.text
            }
        })
        .collect();
    if !lines.contains(&UNREADABLE)
        && (page.notices.contains(&"unreadable_lines")
            || page.structure.notices.contains(&Notice::UnreadableRegion))
    {
        lines.push(UNREADABLE);
    }
    Ok(lines.join("\n"))
}

#[derive(Clone, Copy)]
struct PageStamp {
    version: u32,
    fingerprint: [u8; 32],
    manual: Option<u16>,
    has_image: bool,
    frame: Frame,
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
            frame: Frame::default(),
        });
        Ok(self.version)
    }

    fn approve(
        &self,
        pages: Vec<PageApproval>,
        mut generated: impl FnMut(usize, Option<PageStamp>) -> Result<OcrReviewedPage, Error>,
    ) -> Result<Vec<OcrReviewedPage>, Error> {
        if self.pages.is_empty() {
            return Err(Error::OcrUnresolved);
        }
        let mut overrides = Vec::new();
        overrides.resize_with(self.pages.len(), || None);
        // Validate every override before any OCR. The UI never supplies the
        // text of unmodified pages; desktop resolves those from the source.
        let mut override_bytes = 0usize;
        for page in pages {
            let slot = overrides.get_mut(page.page).ok_or(Error::InvalidReview)?;
            if slot.is_some() {
                return Err(Error::InvalidReview);
            }
            let actual = self.pages[page.page].ok_or(Error::ReviewExpired)?;
            if page.page_version != actual.version {
                return Err(Error::ReviewExpired);
            }
            override_bytes = override_bytes.saturating_add(page.text.len());
            if override_bytes > MAX_OCR_REVIEW_TEXT {
                return Err(Error::TextTooLarge);
            }
            *slot = Some(match page.resolution {
                Resolution::Transcribed if actual.has_image && !page.text.trim().is_empty() => {
                    OcrReviewedPage::Corrected {
                        text: page.text,
                        frame: actual.frame,
                    }
                }
                Resolution::Omitted if page.text.is_empty() => OcrReviewedPage::Omitted,
                _ => return Err(Error::OcrPageBlocked { page: page.page }),
            });
        }
        let mut text_size = 0usize;
        let mut sorted = Vec::with_capacity(overrides.len());
        let mut transcribed = false;
        for (index, edited) in overrides.into_iter().enumerate() {
            let page = match edited {
                Some(page) => page,
                None => generated(index, self.pages[index])?,
            };
            // Include the existing page separators and fixed omission marker
            // so work stops once the eventual projection exceeds its budget.
            if index != 0 {
                text_size += 2;
            }
            if let Some(text) = page.transcription() {
                if text.trim().is_empty() {
                    return Err(Error::OcrPageBlocked { page: index });
                }
                text_size = text_size.saturating_add(text.len());
                transcribed = true;
            } else {
                text_size += "[PAGE NON TRANSCRITE / PAGE NOT TRANSCRIBED]".len();
            }
            if text_size > MAX_OCR_REVIEW_TEXT {
                return Err(Error::TextTooLarge);
            }
            sorted.push(page);
        }
        if !transcribed {
            return Err(Error::OcrUnresolved);
        }
        Ok(sorted)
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
    /// An explicit correction to the visible page, bound to its preview version.
    Transcribed,
    /// The user explicitly did not transcribe this page; only a neutral marker survives.
    Omitted,
}

#[tauri::command]
pub(super) async fn approve_ocr_review(
    app: AppHandle,
    window: tauri::Window,
    selection: Selection,
    session_id: u32,
    pages: Vec<PageApproval>,
) -> Result<Review, Error> {
    exclusive(app, move |state: &State| {
        let inspection = state.workspace()?.import_revision(&selection)?;
        let revision = inspection.revision_id().to_owned();
        let mut current = state.ocr.lock().map_err(|_| Error::ProcessingFailed)?;
        let session = current
            .as_mut()
            .filter(|s| s.selection == selection && s.id == session_id)
            .ok_or(Error::ReviewExpired)?;
        if session.revision != revision {
            return Err(Error::StaleRevision);
        }
        // The bar and its cancellation come before any page is read again.
        let mut job = if state.model_preferences().detection_engine
            == super::model_preferences::DetectionEngine::Nemo
        {
            Some(super::import_document::Job::start(state, &selection)?)
        } else {
            None
        };
        let total = session.ledger.pages.len();
        let source = &mut session.source;
        let reader = &mut session.reader;
        let pages = session.ledger.approve(pages, |index, visited| {
            if let Some(job) = job.as_ref() {
                job.reading_page(&window, index, total)?;
            }
            let manual = visited
                .and_then(|stamp| stamp.manual)
                .map(ocr_preview::orientation::QuarterTurn::try_from)
                .transpose()
                .map_err(|_| Error::InvalidSelection)?;
            let page = source.preview_with_rotation(reader, index, manual)?;
            if let Some(stamp) = visited
                && stamp.fingerprint != fingerprint(&page)?
            {
                return Err(Error::ReviewExpired);
            }
            let text = generated_text(&page)?;
            Ok(OcrReviewedPage::Generated(GeneratedPage::from_preview(
                text, &page,
            )))
        })?;
        if let Some(job) = job.as_ref() {
            job.opening_model(&window)?;
        }
        let draft = super::nemo_engine::inspect(
            state,
            &window,
            job.as_ref(),
            &revision,
            |model, route| match route {
                super::nemo_engine::InspectRoute::Standard => {
                    inspection.inspect_ocr(session.original.clone(), pages, model)
                }
                super::nemo_engine::InspectRoute::Names => {
                    #[cfg(feature = "names-dictionary")]
                    return inspection.inspect_ocr_names(session.original.clone(), pages, model);
                    #[cfg(not(feature = "names-dictionary"))]
                    Err(anonym_service::ExportError::InterventionRequired)
                }
            },
        )?;
        if let Some(job) = job.as_mut() {
            job.finish()?;
        }
        let is_nemo = draft.report().nemo_profile().is_some();
        let review = state
            .workspace()?
            .begin(&selection, revision, draft)
            .map_err(|error| super::nemo_engine::review_error(is_nemo, error))?;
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
    fn one_click_generates_unvisited_pages_in_source_order() {
        let ledger = ledger();
        let mut visited = Vec::new();
        let approved = ledger
            .approve(Vec::new(), |index, stamp| {
                assert!(stamp.is_none());
                visited.push(index);
                Ok(OcrReviewedPage::Transcribed(format!("page {index}")))
            })
            .unwrap();
        assert_eq!(visited, [0, 1]);
        assert!(matches!(&approved[0], OcrReviewedPage::Transcribed(t) if t == "page 0"));
        assert!(matches!(&approved[1], OcrReviewedPage::Transcribed(t) if t == "page 1"));
    }

    #[test]
    fn applies_sorted_overrides_and_uses_manual_turn_on_unchanged_pages() {
        let mut ledger = ledger();
        let x = ledger.visit(0, [0; 32], None, true).unwrap();
        let y = ledger.visit(1, [1; 32], Some(90), true).unwrap();
        let approved = ledger
            .approve(
                vec![page(0, x, "one corrected", Resolution::Transcribed)],
                |index, stamp| {
                    let stamp = stamp.unwrap();
                    assert_eq!((index, stamp.version, stamp.manual), (1, y, Some(90)));
                    Ok(OcrReviewedPage::Transcribed("two rerendered".into()))
                },
            )
            .unwrap();
        assert!(
            matches!(&approved[0], OcrReviewedPage::Corrected { text, .. } if text == "one corrected")
        );
        assert!(matches!(&approved[1], OcrReviewedPage::Transcribed(t) if t == "two rerendered"));
    }

    #[test]
    fn rejects_invalid_overrides_before_doing_any_work() {
        let mut ledger = ledger();
        let x = ledger.visit(0, [0; 32], None, true).unwrap();
        assert!(matches!(
            ledger.approve(
                vec![page(1, x, "fabricated", Resolution::Transcribed)],
                |_, _| unreachable!()
            ),
            Err(Error::ReviewExpired)
        ));
        assert!(matches!(
            ledger.approve(
                vec![
                    page(0, x, "one", Resolution::Transcribed),
                    page(0, x, "duplicate", Resolution::Transcribed),
                ],
                |_, _| unreachable!()
            ),
            Err(Error::InvalidReview)
        ));
        let new = ledger.visit(0, [0; 32], Some(90), true).unwrap();
        assert_ne!(new, x);
        assert!(matches!(
            ledger.approve(
                vec![page(0, x, "stale", Resolution::Transcribed)],
                |_, _| unreachable!()
            ),
            Err(Error::ReviewExpired)
        ));
    }

    #[test]
    fn blocks_unprocessed_pages_unless_deliberately_omitted_and_never_omits_all() {
        let mut ledger = ledger();
        let x = ledger.visit(0, [0; 32], None, false).unwrap();
        let y = ledger.visit(1, [1; 32], None, true).unwrap();
        assert!(matches!(
            ledger.approve(Vec::new(), |_, _| Ok(OcrReviewedPage::Transcribed(
                " ".into()
            ))),
            Err(Error::OcrPageBlocked { page: 0 })
        ));
        assert!(matches!(
            ledger.approve(
                vec![page(
                    0,
                    x,
                    "invented without image",
                    Resolution::Transcribed
                )],
                |_, _| unreachable!()
            ),
            Err(Error::OcrPageBlocked { page: 0 })
        ));
        assert!(matches!(
            ledger.approve(
                vec![
                    page(0, x, "", Resolution::Omitted),
                    page(1, y, "", Resolution::Omitted),
                ],
                |_, _| unreachable!()
            ),
            Err(Error::OcrUnresolved)
        ));
        let approved = ledger
            .approve(vec![page(0, x, "", Resolution::Omitted)], |index, _| {
                assert_eq!(index, 1);
                Ok(OcrReviewedPage::Transcribed("two".into()))
            })
            .unwrap();
        assert!(matches!(&approved[0], OcrReviewedPage::Omitted));
    }

    #[test]
    fn document_budget_counts_page_breaks_and_omission_markers() {
        let mut ledger = ledger();
        let x = ledger.visit(0, [0; 32], None, true).unwrap();
        assert!(matches!(
            ledger.approve(vec![page(0, x, "", Resolution::Omitted)], |_, _| {
                Ok(OcrReviewedPage::Transcribed(
                    "x".repeat(MAX_OCR_REVIEW_TEXT - 2),
                ))
            }),
            Err(Error::TextTooLarge)
        ));
    }

    fn preview_fixture() -> ocr_preview::Page {
        use ocr_preview::structure::{self, Notice, PageKind};
        let mut structure = structure::analyze(Vec::new(), PageKind::Mixed);
        structure.notices = vec![Notice::AmbiguousLayout];
        ocr_preview::Page {
            page: 3,
            page_count: 7,
            page_kind: anonym_service::pdf::OcrPageKind::Mixed,
            image: "image".into(),
            lines: ["Une ligne imprimée", " ", "Ligne suivante"]
                .into_iter()
                .map(|text| ocr_preview::Line {
                    text: text.into(),
                    bounds: [0.0, 0.0, 0.4, 0.3],
                    pdf_bounds: None,
                })
                .collect(),
            coverage: ocr_preview::Coverage::NeedsReview,
            notices: Vec::new(),
            orientation: ocr_preview::orientation::Decision::unavailable(),
            structure,
            pdf_crop: [0.0, 0.0, 200.0, 200.0],
            pdf_rotation: 0,
            table_hints: Vec::new(),
            table_review: Default::default(),
            #[cfg(windows)]
            tatr: None,
            evidence: Default::default(),
        }
    }

    #[test]
    fn keeps_the_certified_native_projection_exact() {
        let mut page = preview_fixture();
        page.structure.coverage = ocr_preview::structure::Coverage::VerifiedNative;
        page.structure.notices.clear();
        page.structure.text = "Titre\nCase A\tCase B".into();
        assert_eq!(generated_text(&page).unwrap(), "Titre\nCase A\tCase B");
    }

    #[test]
    fn distinguishes_layout_advisories_unreadable_text_and_hard_blockers() {
        let mut page = preview_fixture();
        page.notices.push("rotation_uncertain");
        assert_eq!(
            generated_text(&page).unwrap(),
            format!("Une ligne imprimée\n{UNREADABLE}\nLigne suivante"),
        );
        for reason in [
            "recognition_unavailable",
            "ocr_detection_budget",
            "ocr_recognition_budget",
            "ocr_model_unavailable",
            "ocr_execution_failed",
            "ocr_partial_result",
        ] {
            let mut page = preview_fixture();
            page.notices.push(reason);
            assert!(matches!(
                generated_text(&page),
                Err(Error::OcrPageBlocked { page: 3 })
            ));
        }
        let mut page = preview_fixture();
        page.image.clear();
        assert!(matches!(
            generated_text(&page),
            Err(Error::OcrPageBlocked { page: 3 })
        ));
        let mut page = preview_fixture();
        page.lines.clear();
        assert!(matches!(
            generated_text(&page),
            Err(Error::OcrPageBlocked { page: 3 })
        ));
    }
}
