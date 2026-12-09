//! Aggregates for the frozen projection and actual TXT qualification arms.
use super::{pipeline, *};
use serde::Serialize;

#[derive(Default, Serialize)]
pub(super) struct Runs {
    attempted: u64,
    written: u64,
    blocked_review: u64,
    blocked_guard: u64,
    technical_error: u64,
    restored_exact: u64,
    critical_residual_documents: u64,
    protected_touched_documents: u64,
}

impl Runs {
    pub(super) fn record(&mut self, case: &Case, arm: &pipeline::Arm) {
        self.attempted += 1;
        match arm.disposition {
            "written" => {
                self.written += 1;
                self.restored_exact += u64::from(arm.restored_exact);
                let actual = coverage_spans(arm.replacements.iter().map(|(s, _)| *s).collect());
                self.critical_residual_documents += u64::from(
                    case.entities
                        .iter()
                        .filter(|g| pipeline_critical(g.category))
                        .any(|g| !actual.iter().any(|b| b.start <= g.start && b.end >= g.end)),
                );
                self.protected_touched_documents += u64::from(
                    case.protected
                        .iter()
                        .any(|&s| actual.iter().any(|&b| overlap(b, s))),
                );
            }
            "blocked_review" => self.blocked_review += 1,
            "blocked_guard" => self.blocked_guard += 1,
            _ => self.technical_error += 1,
        }
    }
}

#[derive(Default, Serialize)]
struct Dispositions {
    full_person: u64,
    full_other: u64,
    partial: u64,
    uncovered: u64,
    blocked_review: u64,
    blocked_guard: u64,
    technical_error: u64,
}

impl Dispositions {
    fn record(&mut self, text: &str, span: ByteSpan, arm: &pipeline::Arm) {
        match arm.disposition {
            "written" => {
                let (person, all) = emitted_ranges(arm);
                match (
                    name_coverage(text, span, &person),
                    name_coverage(text, span, &all),
                ) {
                    (2, _) => self.full_person += 1,
                    (_, 2) => self.full_other += 1,
                    (_, 1) => self.partial += 1,
                    _ => self.uncovered += 1,
                }
            }
            "blocked_review" => self.blocked_review += 1,
            "blocked_guard" => self.blocked_guard += 1,
            _ => self.technical_error += 1,
        }
    }
}

fn emitted_ranges(arm: &pipeline::Arm) -> (Vec<ByteSpan>, Vec<ByteSpan>) {
    (
        coverage_spans(
            arm.replacements
                .iter()
                .filter_map(|(s, c)| (*c == Category::Person).then_some(*s))
                .collect(),
        ),
        coverage_spans(arm.replacements.iter().map(|(s, _)| *s).collect()),
    )
}

#[derive(Default, Serialize)]
pub(super) struct Transitions {
    total: u64,
    projection_typed_full: u64,
    projection_all_full: u64,
    projection_partial: u64,
    projection_uncovered: u64,
    historical: Dispositions,
    v0: Dispositions,
    v5: Dispositions,
}
impl Transitions {
    pub(super) fn record(
        &mut self,
        text: &str,
        s: ByteSpan,
        typed: u8,
        all: u8,
        p: &pipeline::PipelineComparison,
    ) {
        self.total += 1;
        self.projection_typed_full += u64::from(typed == 2);
        match all {
            2 => self.projection_all_full += 1,
            1 => self.projection_partial += 1,
            _ => self.projection_uncovered += 1,
        }
        self.historical.record(text, s, &p.historical);
        self.v0.record(text, s, &p.v0);
        self.v5.record(text, s, &p.v5);
    }
}

#[derive(Default, Serialize)]
pub(super) struct Conflicts {
    total: u64,
    v0: Dispositions,
    v5: Dispositions,
}
impl Conflicts {
    pub(super) fn record(&mut self, text: &str, s: ByteSpan, p: &pipeline::PipelineComparison) {
        self.total += 1;
        self.v0.record(text, s, &p.v0);
        self.v5.record(text, s, &p.v5);
    }
}

#[derive(Default, Serialize)]
pub(super) struct Witnesses {
    total: u64,
    historical: Dispositions,
    v0: Dispositions,
    v5: Dispositions,
}

pub(super) fn witnesses(model: &mut ProductionModel, out: &Path) -> Outcome<Witnesses> {
    // Exact texts of the two frozen public witnesses, without annotation markers.
    const SAMPLES: [(&str, &[ByteSpan]); 2] = [
        (
            "Mme Éline Verron signe le mémoire. Index de la même personne : eline ; verron. Token adjacent à conserver : verron2.",
            &[ByteSpan { start: 74, end: 80 }],
        ),
        (
            "Mme Théa Lucie D’Orval signe. Index de la même personne : lucie / d'orval. La série télévisée « Lucie » a repris.",
            &[
                ByteSpan { start: 62, end: 67 },
                ByteSpan { start: 70, end: 77 },
            ],
        ),
    ];
    let mut witnesses = Witnesses::default();
    for (text, spans) in SAMPLES {
        let session = TxtSession::with_seed([0x31; 32]);
        let raw = session.detect(text.as_bytes(), model).map_err(status)?;
        let mut prepared = raw.clone();
        let _ = session
            .prepare_review(text.as_bytes(), &mut prepared)
            .map_err(status)?;
        let people: Vec<_> = prepared
            .entities
            .iter()
            .chain(prepared.identifier_reviews())
            .filter_map(|d| (d.category() == Category::Person).then_some(d.span()))
            .collect();
        let historical: Vec<_> = prepared
            .entities
            .iter()
            .filter_map(|d| (d.category() == Category::Person).then_some(d.span()))
            .collect();
        let other: Vec<_> = prepared
            .entities
            .iter()
            .chain(prepared.identifier_reviews())
            .filter_map(|d| (d.category() != Category::Person).then_some(d.span()))
            .collect();
        let pending: Vec<_> = prepared
            .identifier_reviews()
            .iter()
            .map(|d| d.span())
            .collect();
        let v0 = lexical::evaluate_unified(
            text,
            &people,
            &lexical::evaluate_exhaustive(text, &people, &other),
        );
        let v5 = lexical::evaluate_v5(text, &v0, &historical, &other, &pending);
        if v0.counts["status"] != "ok" || v5.counts["status"] != "ok" {
            return Err("witness did not execute both projection modes");
        }
        let p = pipeline::compare_files(&session, text.as_bytes(), &raw, &v0.edits, &v5.edits, out);
        for &s in spans {
            witnesses.total += 1;
            witnesses.historical.record(text, s, &p.historical);
            witnesses.v0.record(text, s, &p.v0);
            witnesses.v5.record(text, s, &p.v5);
        }
    }
    Ok(witnesses)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    #[ignore = "requires pinned GLiNER and ONNX Runtime"]
    fn username_witnesses_with_real_model() {
        let models = PathBuf::from(std::env::var_os("M73_V5_MODELS").expect("model path"));
        let ort = PathBuf::from(std::env::var_os("M73_V5_ORT").expect("runtime path"));
        let out = PathBuf::from(std::env::var_os("M73_V5_OUT").expect("private output path"));
        let output = output_directory(&out).expect("private output");
        let mut engine = ProductionModel::load(&models, &ort).expect("pinned model");
        let witnesses = witnesses(&mut engine, &output).expect("witnesses");
        assert_eq!(witnesses.total, 3);
        assert_eq!(witnesses.historical.full_other, 3);
        println!("{}", serde_json::to_string(&witnesses).unwrap());
    }
}

#[derive(Default, Serialize)]
pub(super) struct PairedRuns {
    historical_v0_both_written: u64,
    historical_v0_identical: u64,
    historical_v5_both_written: u64,
    historical_v5_identical: u64,
    v0_v5_both_written: u64,
    v0_v5_identical: u64,
    v0_newly_review_blocked: u64,
    v5_newly_review_blocked: u64,
    v0_new_critical_when_written: u64,
    v5_new_critical_when_written: u64,
}
impl PairedRuns {
    pub(super) fn record(&mut self, case: &Case, p: &pipeline::PipelineComparison) {
        let cmp = |a: &pipeline::Arm, b: &pipeline::Arm| {
            let both = a.disposition == "written" && b.disposition == "written";
            (
                u64::from(both),
                u64::from(
                    both && a.output_fingerprint.is_some()
                        && a.output_fingerprint == b.output_fingerprint,
                ),
            )
        };
        let (both, same) = cmp(&p.historical, &p.v0);
        self.historical_v0_both_written += both;
        self.historical_v0_identical += same;
        let (both, same) = cmp(&p.historical, &p.v5);
        self.historical_v5_both_written += both;
        self.historical_v5_identical += same;
        let (both, same) = cmp(&p.v0, &p.v5);
        self.v0_v5_both_written += both;
        self.v0_v5_identical += same;
        let hist_spans = emitted_ranges(&p.historical).1;
        let residual = |arm: &pipeline::Arm| {
            if arm.disposition != "written" {
                return false;
            }
            let now = emitted_ranges(arm).1;
            let covers = |g: &GoldMention, ranges: &[ByteSpan]| {
                ranges.iter().any(|b| b.start <= g.start && b.end >= g.end)
            };
            case.entities
                .iter()
                .filter(|g| pipeline_critical(g.category))
                .any(|g| {
                    !covers(g, &now)
                        && (p.historical.disposition != "written" || covers(g, &hist_spans))
                })
        };
        self.v0_newly_review_blocked += u64::from(
            p.historical.disposition == "written" && p.v0.disposition == "blocked_review",
        );
        self.v5_newly_review_blocked += u64::from(
            p.historical.disposition == "written" && p.v5.disposition == "blocked_review",
        );
        self.v0_new_critical_when_written += u64::from(residual(&p.v0));
        self.v5_new_critical_when_written += u64::from(residual(&p.v5));
    }
}

fn pipeline_critical(category: Category) -> bool {
    // Match the real export guard's category set. The earlier projections
    // retain their original narrower M7.3 diagnostic metric.
    high_risk(category)
        || matches!(
            category,
            Category::PhoneNumber
                | Category::Email
                | Category::IdentityCard
                | Category::LicensePlate
        )
}
