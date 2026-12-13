use crate::{Quality, Result};
use pseudocraft_engine::{Analysis, ReviewReason};
use serde::Serialize;
use serde_json::{Value, json};
use std::collections::BTreeMap;

const FOUNDATION: &str = include_str!("../reference/core-v2-first-replay.json");

#[derive(Serialize)]
pub struct Loss {
    fn_exact: usize,
    fp_exact: usize,
    invariants_intersected: usize,
    review_rows: usize,
    total: usize,
}

impl Loss {
    fn new(
        fn_exact: usize,
        fp_exact: usize,
        invariants_intersected: usize,
        review_rows: usize,
    ) -> Self {
        Self {
            fn_exact,
            fp_exact,
            invariants_intersected,
            review_rows,
            total: 20 * fn_exact + 4 * fp_exact + 8 * invariants_intersected + review_rows,
        }
    }

    fn from_report(report: &Value, review_rows: usize) -> Result<Self> {
        let n = |key| -> Result<usize> {
            Ok(usize::try_from(
                report[key].as_u64().ok_or("missing frozen metric")?,
            )?)
        };
        let exact = n("exact_matches")?;
        Ok(Self::new(
            n("reference")?
                .checked_sub(exact)
                .ok_or("invalid frozen recall")?,
            n("predictions")?
                .checked_sub(exact)
                .ok_or("invalid frozen precision")?,
            if report.get("explicit_invariants_touched").is_some() {
                n("explicit_invariants_touched")?
            } else {
                n("explicit_invariants_intersected")?
            },
            review_rows,
        ))
    }
}

#[derive(Default, Serialize)]
pub struct Ergonomics {
    words: usize,
    review_rows: usize,
    review_rows_per_1000_words: Option<f64>,
    row_reduction_pct_vs_foundation: Option<f64>,
    row_reduction_pct_vs_historical_s2: Option<f64>,
    rows_by_category: BTreeMap<String, usize>,
    rows_by_review_reason: BTreeMap<String, usize>,
    // No action/gesture model at V2.1: never substitute the review-row count.
    mandatory_user_decisions: Option<usize>,
    user_decisions_per_1000_words: Option<f64>,
    decision_reduction_pct_vs_foundation: Option<f64>,
    decision_reduction_pct_vs_historical_s2: Option<f64>,
    user_decisions_by_category: Option<BTreeMap<String, usize>>,
    user_decisions_by_review_reason: Option<BTreeMap<String, usize>>,
    observed_user_gestures: Option<usize>,
}

fn reduction(reference: usize, current: usize) -> Option<f64> {
    (reference != 0).then(|| 100.0 * (reference as f64 - current as f64) / reference as f64)
}

fn count_ref(value: &Value) -> Result<usize> {
    Ok(value
        .as_u64()
        .ok_or("missing frozen review count")?
        .try_into()?)
}

impl Ergonomics {
    fn measure(&mut self, words: usize, analysis: &Analysis) {
        self.words += words;
        for row in analysis.review_items() {
            self.review_rows += 1;
            let mention = &analysis.mentions()[row.mention.0];
            let category = match mention.categories.as_slice() {
                [only] => only.as_str(),
                [] => "uncategorized",
                _ => "multiple_categories",
            };
            let reason = match row.reason {
                ReviewReason::AdmissionRequired => "admission_required",
                ReviewReason::CompetingGeometry => "competing_geometry",
                ReviewReason::ProtectionRequired => "protection_required",
            };
            *self.rows_by_category.entry(category.into()).or_default() += 1;
            *self.rows_by_review_reason.entry(reason.into()).or_default() += 1;
        }
    }

    fn compare(&mut self, foundation: usize, historic: Option<usize>) {
        self.review_rows_per_1000_words =
            (self.words != 0).then(|| self.review_rows as f64 * 1000.0 / self.words as f64);
        self.row_reduction_pct_vs_foundation = reduction(foundation, self.review_rows);
        self.row_reduction_pct_vs_historical_s2 =
            historic.and_then(|rows| reduction(rows, self.review_rows));
    }
}

pub struct Convergence {
    baseline: Value,
    total: Ergonomics,
    documents: Vec<Value>,
}

impl Convergence {
    pub fn new() -> Result<Self> {
        Ok(Self {
            baseline: serde_json::from_str(FOUNDATION)?,
            total: Ergonomics::default(),
            documents: Vec::new(),
        })
    }

    fn foundation_doc(&self, id: &str) -> Result<&Value> {
        self.baseline["documents"]
            .as_array()
            .and_then(|docs| docs.iter().find(|row| row["id"] == id))
            .ok_or_else(|| "missing frozen dossier".into())
    }

    pub fn foundation_rows(&self, id: &str) -> Result<usize> {
        count_ref(&self.foundation_doc(id)?["core_v2"]["review_items"])
    }

    pub fn record(
        &mut self,
        id: &str,
        words: usize,
        analysis: &Analysis,
        quality: &Quality,
        historic_rows: Option<usize>,
    ) -> Result<()> {
        let previous = self.foundation_doc(id)?;
        let initial_rows = count_ref(&previous["core_v2"]["review_items"])?;
        let mut dossier = Ergonomics::default();
        dossier.measure(words, analysis);
        dossier.compare(initial_rows, historic_rows);
        let loss = Loss::new(
            quality.reference - quality.exact_matches,
            quality.predictions - quality.exact_matches,
            quality.explicit_invariants_touched,
            dossier.review_rows,
        );
        let initial_loss =
            Loss::from_report(&previous["core_v2_unresolved_mentions"], initial_rows)?;
        let historic_loss = historic_rows
            .map(|r| {
                Loss::from_report(
                    &previous["historic_replay_pre_review"]["candidate_metrics"],
                    r,
                )
            })
            .transpose()?;
        self.total.measure(words, analysis);
        self.documents.push(json!({
            "id": id, "loss":loss, "review":dossier,
            "foundation_loss":initial_loss, "historical_s2_loss":historic_loss,
            "foundation_review_rows":initial_rows, "historical_s2_review_rows":historic_rows
        }));
        Ok(())
    }

    pub fn finish(mut self, quality: &Value, historic_rows: Option<usize>) -> Result<Value> {
        let initial_rows = count_ref(&self.baseline["core_v2_unresolved_review_items"])?;
        self.total.compare(initial_rows, historic_rows);
        let loss = Loss::from_report(quality, self.total.review_rows)?;
        let initial_loss =
            Loss::from_report(&self.baseline["core_v2_unresolved_mentions"], initial_rows)?;
        let historical_loss = historic_rows
            .map(|r| Loss::from_report(&self.baseline["historic_replay_pre_review"]["candidates_on_measured_documents"], r))
            .transpose()?;
        Ok(json!({
            "stage":"pre_review_candidates",
            "loss":loss, "review":self.total,
            "foundation_loss":initial_loss, "historical_s2_loss":historical_loss,
            "foundation_review_rows":initial_rows, "historical_s2_review_rows":historic_rows,
            "documents":self.documents,
        }))
    }
}

fn display(value: &Value) -> String {
    if let Some(n) = value.as_u64() {
        n.to_string()
    } else if let Some(n) = value.as_f64() {
        format!("{n:.1}")
    } else {
        "n/m".into()
    }
}

pub fn print_table(report: &Value) {
    eprintln!(
        "{:<8} {:>7} {:>8} {:>8} {:>9} {:>9} {:>11}",
        "Dossier", "Loss", "Revues", "/1000", "% socle", "% S2", "Décisions"
    );
    if let Some(docs) = report["documents"].as_array() {
        for row in docs {
            print_row(row["id"].as_str().unwrap_or("?"), row);
        }
    }
    print_row("Total", report);
    eprintln!(
        "Références : loss socle {}, S2 historique {}. n/m : non mesuré.",
        display(&report["foundation_loss"]["total"]),
        display(&report["historical_s2_loss"]["total"]),
    );
    eprintln!(
        "Revues par catégorie : {}",
        report["review"]["rows_by_category"]
    );
    eprintln!(
        "Revues par motif : {}",
        report["review"]["rows_by_review_reason"]
    );
}

fn print_row(name: &str, row: &Value) {
    let review = &row["review"];
    eprintln!(
        "{name:<8} {:>7} {:>8} {:>8} {:>9} {:>9} {:>11}",
        display(&row["loss"]["total"]),
        display(&review["review_rows"]),
        display(&review["review_rows_per_1000_words"]),
        display(&review["row_reduction_pct_vs_foundation"]),
        display(&review["row_reduction_pct_vs_historical_s2"]),
        display(&review["mandatory_user_decisions"]),
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loss_weights_and_signed_review_deltas_stay_explicit() {
        assert_eq!(Loss::new(137, 477, 373, 1032).total, 8664);
        assert_eq!(Loss::new(137, 223, 130, 766).total, 5438);
        assert_eq!(reduction(50, 25), Some(50.0));
        assert_eq!(reduction(50, 75), Some(-50.0));
        assert_eq!(reduction(0, 0), None);
    }
}
