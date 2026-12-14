use crate::{Document, Error, Observation, Source, Span};

/// A caller-authorized, independent protection obligation. Authorization
/// belongs to the rule owner, not to the observed label or detector score.
#[derive(Clone)]
pub struct ProtectionMandate<'doc> {
    pub(crate) document: &'doc Document,
    pub(crate) obligation: Mandate,
}

#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct Mandate {
    span: Span,
    authority: String,
}

impl Mandate {
    pub fn span(&self) -> Span {
        self.span
    }
    pub fn authority(&self) -> &str {
        &self.authority
    }
}

impl<'doc> ProtectionMandate<'doc> {
    /// Explicit trust boundary: the caller must have verified the rule's
    /// output is mandatory. A neural or merely manual assertion is refused.
    pub fn from_authorized_rule(rule: &Observation<'doc>) -> Result<Self, Error> {
        let authority = rule
            .provenance
            .as_deref()
            .filter(|s| !s.trim().is_empty())
            .ok_or(Error::InvalidMandate)?;
        if rule.source != Source::Rule {
            return Err(Error::InvalidMandate);
        }
        rule.document.slice(rule.span)?;
        Ok(Self {
            document: rule.document,
            obligation: Mandate {
                span: rule.span,
                authority: authority.into(),
            },
        })
    }
}

pub(crate) fn intersects(a: Span, b: Span) -> bool {
    a.start < b.end && b.start < a.end
}
