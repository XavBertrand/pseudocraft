//! Exact C11 nominal hypotheses carried independently of optional diagnostics.
//! These are observations, not admitted detections or identity authorizations.
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NominalRole {
    Person,
    FullName,
    FirstName,
    LastName,
    MiddleName,
}

impl NominalRole {
    #[cfg(feature = "nemo-c11")]
    pub(crate) fn native_label(self) -> &'static str {
        match self {
            Self::Person => "person",
            Self::FullName => "full_name",
            Self::FirstName => "first_name",
            Self::LastName => "last_name",
            Self::MiddleName => "middle_name",
        }
    }

    #[cfg(feature = "nemo-c11")]
    pub(crate) fn parse(label: &str) -> Option<Self> {
        Some(match label {
            "person" => Self::Person,
            "full_name" => Self::FullName,
            "first_name" => Self::FirstName,
            "last_name" => Self::LastName,
            "middle_name" => Self::MiddleName,
            _ => return None,
        })
    }
}

/// One exact geometry + label from the C11 detector, coalesced by maximum
/// native score over overlapping windows. Scores are not calibrated and
/// hypotheses sharing an observation are not independent.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NominalHypothesis {
    pub start: usize,
    pub end: usize,
    pub role: NominalRole,
    pub score: f32,
}

impl NominalHypothesis {
    fn key(&self) -> (usize, usize, NominalRole) {
        (self.start, self.end, self.role)
    }

    fn valid(&self, source: &str) -> bool {
        self.start < self.end
            && source.get(self.start..self.end).is_some()
            && (0.0..=1.0).contains(&self.score)
    }
}

/// The source seal is for local source matching only, never a diagnostic ID.
/// This type has no source text, pseudonym, prompt, or lexical fingerprint.
#[derive(Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NominalEvidence {
    source_sha256: Option<[u8; 32]>,
    rows: Vec<NominalHypothesis>,
}

impl NominalEvidence {
    #[cfg(any(feature = "nemo-c11", test))]
    pub(crate) fn from_source(
        source: &str,
        rows: impl IntoIterator<Item = NominalHypothesis>,
    ) -> Option<Self> {
        let mut rows: Vec<_> = rows.into_iter().collect();
        if !rows.iter().all(|row| row.valid(source)) {
            return None;
        }
        // Normalize signed zeros to keep serialization deterministic.
        for row in &mut rows {
            if row.score == 0.0 {
                row.score = 0.0;
            }
        }
        rows.sort_unstable_by(|a, b| {
            a.key()
                .cmp(&b.key())
                .then_with(|| b.score.total_cmp(&a.score))
        });
        rows.dedup_by_key(|row| row.key());
        Some(Self {
            source_sha256: Some(Sha256::digest(source).into()),
            rows,
        })
    }

    pub fn is_available(&self) -> bool {
        self.source_sha256.is_some()
    }

    pub fn checked_for_source(&self, source: &str) -> bool {
        let Some(expected) = self.source_sha256 else {
            return self.rows.is_empty();
        };
        expected == <[u8; 32]>::from(Sha256::digest(source))
            && self.rows.iter().all(|row| row.valid(source))
            && self.rows.windows(2).all(|p| p[0].key() < p[1].key())
    }

    pub fn observations(&self) -> &[NominalHypothesis] {
        &self.rows
    }

    pub fn roles_at(&self, start: usize, end: usize) -> &[NominalHypothesis] {
        let span = |row: &NominalHypothesis| (row.start, row.end);
        let from = self.rows.partition_point(|row| span(row) < (start, end));
        let to = self.rows.partition_point(|row| span(row) <= (start, end));
        &self.rows[from..to]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exact_roles_are_source_bound_role_distinct_and_not_votes() {
        let mut row = NominalHypothesis {
            start: 0,
            end: 6,
            role: NominalRole::FirstName,
            score: 0.9,
        };
        let source = "Éloïx";
        let weak = NominalHypothesis { score: 0.25, ..row };
        // Include the complete multibyte spelling, not a byte-fragment.
        row.end = source.len();
        let other = NominalHypothesis {
            role: NominalRole::LastName,
            ..row
        };
        let weak = NominalHypothesis {
            end: source.len(),
            ..weak
        };
        let result = NominalEvidence::from_source(source, [weak, row, other]).unwrap();
        assert_eq!(result.roles_at(0, source.len()), &[row, other]);
        assert!(result.checked_for_source(source));
        assert!(!result.checked_for_source("Éloïf"));
        assert!(
            NominalEvidence::from_source(source, [NominalHypothesis { start: 1, ..row }]).is_none()
        );
        assert!(
            NominalEvidence::from_source(
                source,
                [NominalHypothesis {
                    score: f32::NAN,
                    ..row
                }]
            )
            .is_none()
        );
    }
}
