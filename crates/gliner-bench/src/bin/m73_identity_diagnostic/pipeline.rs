//! Developer-only qualification via the real TXT review and rewrite APIs.
//! This is not the Windows Store publisher or DPAPI qualification.
use super::{ByteSpan, Category, DetectionReport, TxtSession, Value, json, status};
use anonym_core::txt::identity_diagnostics::diagnostic_stage_lexical_reviews;
use sha2::{Digest, Sha256};
use std::{
    fs::{self, OpenOptions},
    io::Write,
    path::Path,
};

pub(super) struct Arm {
    pub(super) summary: Value,
    pub(super) disposition: &'static str,
    pub(super) restored_exact: bool,
    /// Verified output equality checks only. Never serialize this fingerprint.
    pub(super) output_fingerprint: Option<[u8; 32]>,
    /// Exact source spans and the effective category after all real guards.
    /// Memory only, never emitted to public aggregate reports.
    pub(super) replacements: Vec<(ByteSpan, Category)>,
}

pub(super) struct PipelineComparison {
    pub(super) historical: Arm,
    pub(super) v0: Arm,
    pub(super) v5: Arm,
}

fn arm(
    original: &TxtSession,
    input: &[u8],
    detected: &DetectionReport,
    lexical_spans: &[ByteSpan],
    output: Option<&Path>,
) -> Arm {
    let result = |phase: &str, outcome: &str, admission: Value, pending: Option<usize>| Arm {
        summary: json!({
            "status": outcome, "stage": phase, "admission": admission, "pending_decisions": pending,
            "approval_supplied": false, "published": false, "substitution_count": null,
            "restored_exact_bytes": null, "store_dpapi_exercised": false
        }),
        replacements: vec![],
        restored_exact: false,
        output_fingerprint: None,
        disposition: match phase {
            "mandatory_review" => "blocked_review",
            "export_guard" | "rewrite"
                if matches!(
                    outcome,
                    "review_required"
                        | "unmasked_critical"
                        | "unmasked_sensitive"
                        | "integrity"
                        | "alias_collision_or_exhaustion"
                        | "identity_conflict"
                ) =>
            {
                "blocked_guard"
            }
            _ => "technical_error",
        },
    };
    let mut report = detected.clone();
    let admission = match diagnostic_stage_lexical_reviews(input, &mut report, lexical_spans) {
        Ok(admission) => json!(admission),
        Err(error) => return result("pre_review", status(error), Value::Null, None),
    };
    let Ok(mut session) = TxtSession::from_snapshot(original.snapshot()) else {
        return result("initial_dictionary", "integrity", admission, None);
    };
    let plan = match session.prepare_review(input, &mut report) {
        Ok(plan) => plan,
        Err(error) => return result("prepare_review", status(error), admission, None),
    };
    let pending = plan.pending.len();
    if pending > 0 {
        return result(
            "mandatory_review",
            "review_required",
            admission,
            Some(pending),
        );
    }
    let mut approved = report.clone();
    let masks = match approved.resolve_export_review(input, &plan, &[], &report) {
        Ok(masks) => masks,
        Err(error) => return result("export_guard", status(error), admission, Some(0)),
    };
    let rewritten = match session.rewrite(input, approved) {
        Ok(out) => out,
        Err(error) => return result("rewrite", status(error), admission, Some(0)),
    };
    // A JSON encode/decode of the producing dictionary occurs in memory,
    // never on disk. A failure is an integrity result, not a bypass.
    let Ok(snapshot) = serde_json::to_vec(&session.snapshot()) else {
        return result("producing_dictionary", "integrity", admission, Some(0));
    };
    let Ok(dictionary) = serde_json::from_slice(&snapshot)
        .and_then(|state| TxtSession::from_snapshot(state).map_err(serde::de::Error::custom))
    else {
        return result("producing_dictionary", "integrity", admission, Some(0));
    };
    let validate = |published: &[u8]| {
        published == rewritten.bytes
            && std::str::from_utf8(published)
                .is_ok_and(|text| dictionary.restore(text).plain_text.as_bytes() == input)
    };
    // Verify first; never leave an invalid publishable result on failure.
    if !validate(&rewritten.bytes) {
        return result("restore", "integrity", admission, Some(0));
    }
    let bom = if input.starts_with(b"\xef\xbb\xbf") {
        3
    } else {
        0
    };
    let source_body = &input[bom..];
    let output_body = &rewritten.bytes[bom..];
    let spans = rewritten.replacement_spans();
    let effective_entities = &rewritten.detections.entities;
    if spans.len() != effective_entities.len() || spans.len() != rewritten.substitution_count {
        return result("replacement_evidence", "integrity", admission, Some(0));
    }
    let mut replacements = Vec::new();
    for (r, d) in spans.iter().zip(effective_entities) {
        let from = source_body.get(r.source.start..r.source.end);
        let into = output_body.get(r.output.start..r.output.end);
        if r.source != d.span() || from.is_none() || into.is_none() {
            return result("replacement_evidence", "integrity", admission, Some(0));
        }
        if from != into {
            replacements.push((r.source, d.category()));
        }
    }
    let mut published = false;
    if let Some(path) = output {
        let mut options = OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let Ok(mut file) = options.open(path) else {
            return result(
                "write_new_file",
                "io_or_destination_occupied",
                admission,
                Some(0),
            );
        };
        let persisted = file
            .write_all(&rewritten.bytes)
            .and_then(|()| file.sync_all());
        drop(file);
        if persisted.is_err() || !fs::read(path).is_ok_and(|data| validate(&data)) {
            let removed = fs::remove_file(path).is_ok();
            return result(
                "reopen_file",
                if removed {
                    "integrity"
                } else {
                    "integrity_cleanup_failed"
                },
                admission,
                Some(0),
            );
        }
        if fs::remove_file(path).is_err() {
            return result("cleanup_file", "io", admission, Some(0));
        }
        published = true;
    }
    Arm {
        summary: json!({
            "status": if published { "verified_file" } else { "verified_core_output" },
            "stage": "restore", "admission": admission, "pending_decisions": 0,
            "approval_supplied": false, "published": published, "substitution_count": rewritten.substitution_count,
            "guard_neutral_masks": masks, "restored_exact_bytes": true, "store_dpapi_exercised": false
        }),
        replacements,
        restored_exact: true,
        output_fingerprint: Some(Sha256::digest(&rewritten.bytes).into()),
        disposition: if published {
            "written"
        } else {
            "verified_core_output"
        },
    }
}

#[cfg(test)]
pub(super) fn compare(
    session: &TxtSession,
    input: &[u8],
    report: &DetectionReport,
    v0: &[ByteSpan],
    v5: &[ByteSpan],
) -> PipelineComparison {
    PipelineComparison {
        historical: arm(session, input, report, &[], None),
        v0: arm(session, input, report, v0, None),
        v5: arm(session, input, report, v5, None),
    }
}

/// Caller must provide its already validated private output directory and use
/// synthetic inputs. Each optional TXT is created with create_new, reopened,
/// and removed after validation. It is never treated as a durable Store export.
pub(super) fn compare_files(
    session: &TxtSession,
    input: &[u8],
    report: &DetectionReport,
    v0: &[ByteSpan],
    v5: &[ByteSpan],
    private_dir: &Path,
) -> PipelineComparison {
    PipelineComparison {
        historical: arm(
            session,
            input,
            report,
            &[],
            Some(&private_dir.join("historical.verified.txt")),
        ),
        v0: arm(
            session,
            input,
            report,
            v0,
            Some(&private_dir.join("v0.verified.txt")),
        ),
        v5: arm(
            session,
            input,
            report,
            v5,
            Some(&private_dir.join("v5.verified.txt")),
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use anonym_core::inference::{EntitySpan, InferenceEngine, InferenceError, InferenceInput};

    struct SyntheticModel;
    impl InferenceEngine for SyntheticModel {
        fn infer(&mut self, input: InferenceInput<'_>) -> Result<Vec<EntitySpan>, InferenceError> {
            Ok([("Alba Rivelin", "person"), ("julcien", "username")]
                .into_iter()
                .filter_map(|(name, label)| {
                    input.text.find(name).map(|start| EntitySpan {
                        start,
                        end: start + name.len(),
                        label: label.to_owned(),
                        score: 0.99,
                    })
                })
                .collect())
        }
    }

    fn span(input: &str, surface: &str) -> ByteSpan {
        let start = input.find(surface).expect("fixture surface");
        ByteSpan {
            start,
            end: start + surface.len(),
        }
    }

    #[test]
    fn lexical_candidates_never_approve_themselves_or_take_other_type() {
        let body = "Mme Alba Rivelin confirme. Identifiant : julcien. Annexe : Lorbeline.";
        let input = body.as_bytes();
        let base = TxtSession::with_seed([11; 32]);
        let report = base.detect(input, &mut SyntheticModel).unwrap();
        let user = span(body, "julcien");
        let known = span(body, "Rivelin");
        let novel = span(body, "Lorbeline");
        assert!(
            report
                .entities
                .iter()
                .any(|d| d.span() == user && d.category() == Category::Username)
        );
        let out = compare(&base, input, &report, &[known, user, novel], &[known, user]);
        assert_eq!(out.historical.disposition, "verified_core_output");
        assert_eq!(out.v0.disposition, "blocked_review");
        assert_eq!(out.v0.summary["pending_decisions"], 1);
        assert!(out.v0.replacements.is_empty());
        assert!(out.v0.output_fingerprint.is_none());
        assert_eq!(out.v0.summary["admission"]["already_person"], 1);
        assert_eq!(out.v0.summary["admission"]["conflicting_nonperson"], 1);
        assert_eq!(out.v5.replacements, out.historical.replacements);
        assert!(out.v5.replacements.contains(&(user, Category::Username)));
        assert!(out.v5.restored_exact);
        assert!(out.v5.output_fingerprint.is_some());
        assert_eq!(out.v5.output_fingerprint, out.historical.output_fingerprint);
    }

    #[test]
    fn verified_synthetic_files_round_trip_bom_and_crlf_then_leave_no_file() {
        let body = "Mme Alba Rivelin confirme.\r\n";
        let input = format!("\u{feff}{body}");
        let base = TxtSession::with_seed([21; 32]);
        let report = base.detect(input.as_bytes(), &mut SyntheticModel).unwrap();
        let dir = std::env::temp_dir().join(format!(
            "m73-v5-synthetic-file-test-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let mut builder = fs::DirBuilder::new();
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt;
            builder.mode(0o700);
        }
        builder.create(&dir).unwrap();
        let out = compare_files(&base, input.as_bytes(), &report, &[], &[], &dir);
        assert_eq!(out.historical.disposition, "written");
        assert!(out.historical.restored_exact);
        assert!(out.v0.restored_exact && out.v5.restored_exact);
        assert!(fs::read_dir(&dir).unwrap().next().is_none());
        fs::remove_dir(&dir).unwrap();
    }
}
