use super::*;
use anonym_core::txt::DetectionSource;
use lexical::{AblationPolicy, LexicalEvidence, Unified};

#[derive(Default)]
pub(super) struct Evidence {
    model: Vec<ByteSpan>,
    rule: Vec<ByteSpan>,
    direct: Vec<ByteSpan>,
    complete: bool,
}
impl Evidence {
    pub(super) fn from(trace: &Trace, report: &DetectionReport, oracle: bool) -> Self {
        let mut e = Self {
            complete: !oracle
                && trace
                    .counts
                    .get(&Stage::SeedInput)
                    .is_none_or(|s| s.dropped == 0 && s.outside_focus == 0),
            ..Self::default()
        };
        for d in trace
            .events
            .iter()
            .filter(|d| d.stage == Stage::SeedInput && d.category == Some(Category::Person))
        {
            match d.source {
                Some(DetectionSource::Model) => e.model.push(d.span),
                Some(DetectionSource::Rule) => e.rule.push(d.span),
                _ => {}
            }
        }
        // Keep individual intervals: unions would turn adjacent dependent
        // discoveries into an apparently independently admitted parent.
        e.direct = report
            .entities
            .iter()
            .chain(report.identifier_reviews())
            .filter(|d| {
                d.category() == Category::Person
                    && matches!(d.source(), DetectionSource::Model | DetectionSource::Rule)
            })
            .map(|d| d.span())
            .collect();
        e
    }

    pub(super) fn view(&self) -> LexicalEvidence<'_> {
        LexicalEvidence {
            admitted_model: &self.model,
            admitted_rule: &self.rule,
            directly_detected: &self.direct,
            complete: self.complete,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct Selection(pub(super) u8);
impl Selection {
    pub(super) fn parse(text: &str) -> Outcome<Self> {
        let mut mask = 0;
        for value in text.split(',') {
            let bit = match value {
                "v1" => 1,
                "v2" => 2,
                "v3" => 4,
                _ => return Err("V4 expects a comma-separated selection from v1,v2,v3"),
            };
            if mask & bit != 0 {
                return Err("duplicate V4 component");
            }
            mask |= bit;
        }
        Ok(Self(mask))
    }

    pub(super) fn names(self) -> Vec<&'static str> {
        [(1, "v1"), (2, "v2"), (4, "v3")]
            .into_iter()
            .filter_map(|(bit, name)| (self.0 & bit != 0).then_some(name))
            .collect()
    }

    fn policy(self) -> AblationPolicy {
        AblationPolicy {
            independent_seed_only: self.0 & 1 != 0,
            corroborated_fragments: self.0 & 2 != 0,
            protect_other: self.0 & 4 != 0,
        }
    }
}

pub(super) struct Measured {
    pub(super) value: Unified,
    pub(super) wall_us: u64,
    pub(super) cpu_us: Option<u64>,
}

pub(super) fn run(
    text: &str,
    people: &[ByteSpan],
    blocked: &[ByteSpan],
    evidence: &Evidence,
    combined: Option<Selection>,
) -> BTreeMap<&'static str, Measured> {
    [
        ("v1", Some(Selection(1))),
        ("v2", Some(Selection(2))),
        ("v3", Some(Selection(4))),
        ("v4", combined),
    ]
    .into_iter()
    .filter_map(|(name, policy)| {
        let policy = policy?.policy();
        let start = Instant::now();
        let cpu = process_usage().0;
        let value = lexical::evaluate_ablation(text, people, blocked, evidence.view(), policy);
        let wall_us = start.elapsed().as_micros() as u64;
        let cpu_us = process_usage()
            .0
            .zip(cpu)
            .and_then(|(a, b)| a.checked_sub(b));
        Some((
            name,
            Measured {
                value,
                wall_us,
                cpu_us,
            },
        ))
    })
    .collect()
}
