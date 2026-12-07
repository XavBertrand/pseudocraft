//! Aggregate-only Windows PDF -> text export qualification.
#[cfg(not(all(windows, feature = "ocr-preview", feature = "native-test-support")))]
fn main() -> std::process::ExitCode {
    eprintln!("M7 PDF: native Windows and features ocr-preview,native-test-support are required");
    std::process::ExitCode::FAILURE
}

#[cfg(any(
    test,
    all(windows, feature = "ocr-preview", feature = "native-test-support")
))]
mod metrics {
    use serde::Serialize;

    /// Normalize only whitespace and representation of composed Unicode.
    pub fn projection(text: &str) -> String {
        use unicode_normalization::UnicodeNormalization;
        text.nfc()
            .collect::<String>()
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
    }

    fn distance<T: Eq>(a: &[T], b: &[T]) -> Option<usize> {
        // Bound time on unexpectedly large supplied texts; no partial scores.
        if a.len().checked_mul(b.len())? > 25_000_000 {
            return None;
        }
        let mut previous: Vec<usize> = (0..=b.len()).collect();
        let mut current = vec![0; b.len() + 1];
        for (i, x) in a.iter().enumerate() {
            current[0] = i + 1;
            for (j, y) in b.iter().enumerate() {
                current[j + 1] = (previous[j + 1] + 1)
                    .min(current[j] + 1)
                    .min(previous[j] + usize::from(x != y));
            }
            std::mem::swap(&mut current, &mut previous);
        }
        Some(previous[b.len()])
    }

    pub fn count(text: &str, surface: &str) -> usize {
        let word = |c: char| c.is_alphanumeric() || c == '_';
        let left = surface.chars().next().is_some_and(word);
        let right = surface.chars().next_back().is_some_and(word);
        text.match_indices(surface)
            .filter(|(i, hit)| {
                (!left || !text[..*i].chars().next_back().is_some_and(word))
                    && (!right || !text[*i + hit.len()..].chars().next().is_some_and(word))
            })
            .count()
    }

    #[derive(Debug, Serialize)]
    pub struct Evidence {
        pub reference_chars: usize,
        pub character_edits: Option<usize>,
        pub reference_words: usize,
        pub word_edits: Option<usize>,
        pub pii_mentions: usize,
        pub extraction_missing: usize,
        pub original_mentions_visible_after_export: Option<usize>,
        pub extracted_mentions_visible_after_export: Option<usize>,
    }

    pub fn score(gold: &str, text: &str, sensitive: &[String], exported: Option<&str>) -> Evidence {
        let gold = projection(gold);
        let text = projection(text);
        let exported = exported.map(projection);
        let chars: Vec<_> = gold.chars().collect();
        let words: Vec<_> = gold.split_whitespace().collect();
        let mut result = Evidence {
            reference_chars: chars.len(),
            character_edits: distance(&chars, &text.chars().collect::<Vec<_>>()),
            reference_words: words.len(),
            word_edits: distance(&words, &text.split_whitespace().collect::<Vec<_>>()),
            pii_mentions: sensitive.len(),
            extraction_missing: 0,
            original_mentions_visible_after_export: exported.as_ref().map(|_| 0),
            extracted_mentions_visible_after_export: exported.as_ref().map(|_| 0),
        };
        let mut occurrences = std::collections::BTreeMap::<String, usize>::new();
        for surface in sensitive {
            *occurrences.entry(projection(surface)).or_default() += 1;
        }
        for (surface, expected) in occurrences {
            let extracted = count(&text, &surface).min(expected);
            result.extraction_missing += expected - extracted;
            if let Some(output) = exported.as_ref() {
                let hits = count(output, &surface);
                *result
                    .original_mentions_visible_after_export
                    .as_mut()
                    .unwrap() += hits.min(expected);
                *result
                    .extracted_mentions_visible_after_export
                    .as_mut()
                    .unwrap() += hits.min(extracted);
            }
        }
        result
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn distinguish_ocr_miss_from_output_residue() {
            let r = score(
                "Léa Aube, Jean",
                "Le\u{301}a Aube, Jea",
                &["Léa Aube".into(), "Jean".into()],
                Some("Léa Aube, Jea"),
            );
            assert_eq!(r.character_edits, Some(1));
            assert_eq!(r.word_edits, Some(1));
            assert_eq!(r.pii_mentions, 2);
            assert_eq!(r.extraction_missing, 1);
            assert_eq!(r.extracted_mentions_visible_after_export, Some(1));
            assert_eq!(r.original_mentions_visible_after_export, Some(1));
        }

        #[test]
        fn blocked_export_has_no_leakage_denominator() {
            let r = score("Éva Éva", "Éva Évana", &["Éva".into(), "Éva".into()], None);
            assert_eq!(r.extraction_missing, 1);
            assert_eq!(r.original_mentions_visible_after_export, None);
            assert_eq!(count("l'Éva et Évana", "Éva"), 1);
        }
    }
}

#[cfg(all(windows, feature = "ocr-preview", feature = "native-test-support"))]
mod native {
    use super::metrics::{count, projection, score};
    use anonym_core::{inference::direct::ProductionModel, txt::TxtError};
    use anonym_service::{
        ExportError, OcrReviewedPage, Store,
        document::{self, Loaded},
        document_geometry::GeneratedPage,
        ocr_preview::{self, Reader},
    };
    use serde::Deserialize;
    use serde_json::{Value, json};
    use sha2::{Digest, Sha256};
    use std::{
        collections::{BTreeMap, BTreeSet},
        fs,
        io::Read,
        path::{Path, PathBuf},
    };

    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Manifest {
        version: u8,
        synthetic_only: bool,
        cases: Vec<Case>,
    }

    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Case {
        id: String,
        file: String,
        sha256: String,
        reference_text: String,
        sensitive_mentions: Vec<String>,
    }

    fn safe_token(s: &str) -> bool {
        !s.is_empty()
            && s.len() <= 80
            && s.bytes()
                .all(|c| c.is_ascii_alphanumeric() || c == b'-' || c == b'_')
    }

    fn valid(case: &Case) -> bool {
        let Some(stem) = case.file.strip_suffix(".pdf") else {
            return false;
        };
        let mut counts = BTreeMap::<String, usize>::new();
        for item in &case.sensitive_mentions {
            let s = projection(item);
            if s.is_empty() || s.len() > 300 {
                return false;
            }
            *counts.entry(s).or_default() += 1;
        }
        let gold = projection(&case.reference_text);
        safe_token(&case.id)
            && safe_token(stem)
            && case.sha256.len() == 64
            && case.sha256.bytes().all(|b| b.is_ascii_hexdigit())
            && !gold.is_empty()
            && gold.len() <= 20_000
            && !counts.is_empty()
            && case.sensitive_mentions.len() <= 256
            && counts.iter().all(|(item, &n)| count(&gold, item) == n)
    }

    /// Mirror the desktop's generated-transcript policy; this harness does
    /// not simulate edits, omissions, or a browser review ledger.
    fn generated(page: &ocr_preview::Page) -> Option<String> {
        use ocr_preview::structure::{Coverage, Notice};
        const UNREADABLE: &str = "[PASSAGE ILLISIBLE NON TRANSCRIT]";
        if page.requires_transcription_override() {
            return None;
        }
        if page.structure.coverage == Coverage::VerifiedNative {
            return (!page.structure.text.trim().is_empty()).then(|| page.structure.text.clone());
        }
        if !page.lines.iter().any(|line| !line.text.trim().is_empty()) {
            return None;
        }
        let mut lines: Vec<&str> = page
            .lines
            .iter()
            .map(|line| {
                if line.text.trim().is_empty() {
                    UNREADABLE
                } else {
                    line.text.as_str()
                }
            })
            .collect();
        if !lines.contains(&UNREADABLE)
            && (page.notices.contains(&"unreadable_lines")
                || page.structure.notices.contains(&Notice::UnreadableRegion))
        {
            lines.push(UNREADABLE);
        }
        Some(lines.join("\n"))
    }

    fn blocked(error: ExportError) -> &'static str {
        match error {
            ExportError::Txt(TxtError::ReviewRequired | TxtError::IdentityConflict) => "review",
            ExportError::Txt(TxtError::UnmaskedCritical | TxtError::UnmaskedSensitive) => "guard",
            ExportError::NoSubstitutions => "no_substitutions",
            _ => "error",
        }
    }

    fn record(
        case: &Case,
        path: &Path,
        snapshot: &Path,
        assets: &Path,
        reader: &mut Reader,
        model: &mut ProductionModel,
        store: &mut Store,
    ) -> Result<Value, &'static str> {
        let mut result = json!({"status":"intake_refused", "route":null,
             "rendered_pages":0, "source_mentions":case.sensitive_mentions.len()});
        let loaded = match document::load(path) {
            Ok(loaded) => loaded,
            Err(_) => return Ok(result),
        };
        let c = store.create_case(&case.id).map_err(|_| "isolated case")?;
        let inspection = store
            .txt_inspection(&c.id, &c.active_revision)
            .map_err(blocked)?;
        let mut draft = match loaded {
            Loaded::Review(input) => {
                result["route"] = json!("strict_native");
                inspection.inspect_loaded(input, model).map_err(blocked)?
            }
            Loaded::Ocr(input) => {
                result["route"] = json!("confined_ocr");
                result["status"] = json!("render_refused");
                let (mut doc, original) = match input.open_for_review(assets) {
                    Ok(value) => value,
                    Err(_) => return Ok(result),
                };
                result["expected_pages"] = json!(doc.page_count());
                let mut pages = Vec::new();
                let mut observed = Vec::new();
                for i in 0..doc.page_count() {
                    let page = match doc.preview(reader, i) {
                        Ok(page) => page,
                        Err(_) => return Ok(result),
                    };
                    result["rendered_pages"] = json!(i + 1);
                    let recognized = page
                        .lines
                        .iter()
                        .filter(|line| !line.text.trim().is_empty())
                        .count() as u64;
                    result["recognized_lines"] =
                        json!(result["recognized_lines"].as_u64().unwrap_or(0) + recognized);
                    let reasons: Vec<_> = page
                        .notices
                        .iter()
                        .filter(|notice| {
                            matches!(
                                **notice,
                                "recognition_unavailable"
                                    | "ocr_detection_budget"
                                    | "ocr_recognition_budget"
                                    | "ocr_model_unavailable"
                                    | "ocr_execution_failed"
                                    | "ocr_partial_result"
                                    | "empty_raster_transcript"
                                    | "raster_budget"
                                    | "page_not_admitted"
                                    | "render_unavailable"
                                    | "empty_transcript"
                            )
                        })
                        .collect();
                    if !reasons.is_empty() {
                        result["reading_notices"] = json!(reasons);
                    }
                    match generated(&page) {
                        Some(s) => {
                            observed.push(s.clone());
                            pages.push(OcrReviewedPage::Generated(GeneratedPage::from_preview(
                                s, &page,
                            )));
                        }
                        None => {
                            // A partial observation is not compared to the full golden text.
                            result["status"] = json!("ocr_review_blocked");
                            return Ok(result);
                        }
                    }
                }
                // Capture measured extraction even if the downstream model refuses it.
                result["extraction"] = json!(score(
                    &case.reference_text,
                    &observed.join("\n\n"),
                    &case.sensitive_mentions,
                    None
                ));
                match inspection.inspect_ocr(original, pages, model) {
                    Ok(value) => value,
                    Err(err) => {
                        result["status"] = json!(blocked(err));
                        return Ok(result);
                    }
                }
            }
        };
        let text = zeroize::Zeroizing::new(draft.text().to_owned());
        result["extraction"] = json!(score(
            &case.reference_text,
            &text,
            &case.sensitive_mentions,
            None
        ));
        let plan = match store.prepare_txt_review(&c.id, &c.active_revision, &mut draft) {
            Ok(plan) => plan,
            Err(err) => {
                result["status"] = json!(blocked(err));
                return Ok(result);
            }
        };
        if !plan.pending.is_empty() {
            result["status"] = json!("review");
            return Ok(result);
        }
        let preview = match store.preview_txt(&c.id, &c.active_revision, &mut draft) {
            Ok(preview) => preview,
            Err(err) => {
                result["status"] = json!(blocked(err));
                return Ok(result);
            }
        };
        let record = match store.export_txt(&c.id, &c.active_revision, draft, snapshot) {
            Ok(record) => record,
            Err(err) => {
                result["status"] = json!(blocked(err));
                return Ok(result);
            }
        };
        let output = zeroize::Zeroizing::new(fs::read_to_string(snapshot).map_err(|_| "artifact")?);
        let revision = store
            .revision(&c.id, &record.revision_id)
            .map_err(|_| "revision")?;
        result["status"] = json!("exported");
        result["artifact_matches_preview"] = json!(*output == preview.text);
        result["restores_exact_projection"] =
            json!(revision.dictionary.restore(&output).plain_text == *text);
        result["extraction"] = json!(score(
            &case.reference_text,
            &text,
            &case.sensitive_mentions,
            Some(&output)
        ));
        Ok(result)
    }

    pub fn run() -> Result<i32, &'static str> {
        // Even a native-only manifest requires this pin to prevent a benchmark
        // run from unexpectedly exercising the unconfined PDF fallback.
        let pin = option_env!("PSEUDOCRAFT_PDFIUM_WORKER_SHA256")
            .ok_or("compile-time worker pin required")?;
        if pin.len() != 64 || !pin.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err("invalid compile-time worker pin");
        }
        let args: Vec<PathBuf> = std::env::args_os().skip(1).map(PathBuf::from).collect();
        let (private, inputs) = match args.split_first() {
            Some((flag, rest)) if flag.as_os_str() == "--local-private" => (true, rest),
            _ => (false, args.as_slice()),
        };
        let [manifest_path, assets, ocr_assets, detector, runtime] = inputs else {
            return Err(
                "usage: [--local-private] MANIFEST WORKER_ASSETS OCR_ASSETS GLINER_DIR ORT_DLL",
            );
        };
        if private
            && ["CI", "GITHUB_ACTIONS", "RUNNER_TEMP"]
                .iter()
                .any(|key| std::env::var_os(key).is_some())
        {
            return Err("private qualification unavailable on CI");
        }
        let mut data = Vec::new();
        fs::File::open(manifest_path)
            .map_err(|_| "manifest unavailable")?
            .take(2_000_001)
            .read_to_end(&mut data)
            .map_err(|_| "manifest unavailable")?;
        if data.len() > 2_000_000 {
            return Err("manifest too large");
        }
        let manifest: Manifest = serde_json::from_slice(&data).map_err(|_| "malformed manifest")?;
        if manifest.version != 1
            || manifest.synthetic_only == private
            || manifest.cases.is_empty()
            || manifest.cases.len() > 128
            || manifest.cases.iter().any(|c| !valid(c))
            || manifest
                .cases
                .iter()
                .map(|c| &c.id)
                .collect::<BTreeSet<_>>()
                .len()
                != manifest.cases.len()
        {
            return Err("invalid qualification manifest");
        }
        let root = manifest_path
            .parent()
            .ok_or("manifest directory required")?;
        let work = tempfile::tempdir().map_err(|_| "isolated directory")?;
        let mut store = Store::open_test_native(&work.path().join("m7.sqlite3"))
            .map_err(|_| "isolated native store")?;
        let mut reader = Reader::load(ocr_assets, runtime).map_err(|_| "production OCR assets")?;
        let mut model =
            ProductionModel::load(detector, runtime).map_err(|_| "production GLiNER assets")?;
        let mut rows = Vec::new();
        for (i, case) in manifest.cases.iter().enumerate() {
            let from = root.join(&case.file);
            let meta = fs::symlink_metadata(&from).map_err(|_| "fixture unavailable")?;
            if !meta.is_file() || meta.len() == 0 || meta.len() > 16_000_000 {
                return Err("invalid fixture bytes");
            }
            let mut bytes = Vec::new();
            fs::File::open(from)
                .map_err(|_| "fixture unavailable")?
                .take(16_000_001)
                .read_to_end(&mut bytes)
                .map_err(|_| "fixture unavailable")?;
            if bytes.len() as u64 != meta.len() {
                return Err("fixture length changed");
            }
            if format!("{:x}", Sha256::digest(&bytes)) != case.sha256.to_ascii_lowercase() {
                return Err("fixture hash mismatch");
            }
            // Bind the production service to a private fixture snapshot, not an
            // input that can change after the harness verifies its hash.
            let input = work.path().join(format!("case-{i}.pdf"));
            let export = work.path().join(format!("case-{i}.txt"));
            fs::write(&input, &bytes).map_err(|_| "snapshot unavailable")?;
            let mut row = record(
                case,
                &input,
                &export,
                assets,
                &mut reader,
                &mut model,
                &mut store,
            )
            .unwrap_or_else(
                |status| json!({"status":status, "source_mentions":case.sensitive_mentions.len()}),
            );
            if export.exists() {
                fs::remove_file(export).map_err(|_| "artifact cleanup")?;
            }
            row["case_index"] = json!(i);
            rows.push(row);
        }
        let failures = rows
            .iter()
            .filter(|r| {
                r["status"] == "error"
                    || (r["status"] == "exported"
                        && (r["restores_exact_projection"] != true
                            || r["artifact_matches_preview"] != true))
            })
            .count();
        let exports = rows.iter().filter(|r| r["status"] == "exported").count();
        let mut totals: BTreeMap<&str, u64> = BTreeMap::new();
        for row in &rows {
            let e = &row["extraction"];
            for key in [
                "character_edits",
                "word_edits",
                "pii_mentions",
                "extraction_missing",
                "original_mentions_visible_after_export",
                "extracted_mentions_visible_after_export",
            ] {
                if let Some(value) = e[key].as_u64() {
                    *totals.entry(key).or_default() += value;
                }
            }
            if e["character_edits"].is_number() {
                *totals.entry("reference_chars_scored").or_default() +=
                    e["reference_chars"].as_u64().unwrap_or_default();
            }
            if e["word_edits"].is_number() {
                *totals.entry("reference_words_scored").or_default() +=
                    e["reference_words"].as_u64().unwrap_or_default();
            }
            if row["status"] == "exported" {
                let gold = e["pii_mentions"].as_u64().unwrap_or_default();
                let missing = e["extraction_missing"].as_u64().unwrap_or_default();
                *totals.entry("gold_mentions_in_exports").or_default() += gold;
                *totals.entry("extracted_mentions_in_exports").or_default() +=
                    gold.saturating_sub(missing);
            }
        }
        println!(
            "{}",
            json!({"schema":1,"synthetic_only":!private,
             "worker_pinned":true,"observable":"durable_txt_export_native_dpapi",
             "exact_surface_case_sensitive":true,"documents":rows.len(), "exported":exports,
             "failures":failures, "totals":totals, "cases":rows})
        );
        Ok(i32::from(failures > 0 || exports == 0))
    }
}

#[cfg(all(windows, feature = "ocr-preview", feature = "native-test-support"))]
fn main() -> std::process::ExitCode {
    // Panic messages can contain assertion operands or local paths.
    std::panic::set_hook(Box::new(|_| {}));
    match std::panic::catch_unwind(native::run) {
        Ok(Ok(0)) => std::process::ExitCode::SUCCESS,
        Ok(Ok(_)) => std::process::ExitCode::FAILURE,
        Ok(Err(code)) => {
            eprintln!("M7 PDF: {code}");
            std::process::ExitCode::FAILURE
        }
        Err(_) => {
            eprintln!("M7 PDF: internal failure");
            std::process::ExitCode::FAILURE
        }
    }
}
