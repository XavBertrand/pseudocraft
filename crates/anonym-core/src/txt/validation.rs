//! Contextual admission changes the evidence for one occurrence only.
//! Source-sensitive validation never revokes an independent rule detection.
use super::{ByteSpan, Category, observations::Evidence, rules, surface::restoration_boundary};

pub(super) enum ContextualDecision {
    Accept,
    Review(Option<Evidence>),
    Reject(Evidence),
    Reclassify(Category),
}

pub(super) struct CandidateContext<'a> {
    pub source: &'a str,
    pub span: ByteSpan,
    pub surface: &'a str,
    pub category: Category,
    pub reserved: bool,
    pub deterministic_category: Option<Category>,
    pub completed_organization: bool,
    pub nominative_cue: bool,
}

impl CandidateContext<'_> {
    pub(super) fn decide(self) -> ContextualDecision {
        let Self {
            source,
            span,
            surface,
            category,
            reserved,
            deterministic_category,
            completed_organization,
            nominative_cue,
        } = self;
        let before = &source[..span.start];
        let after = &source[span.end..];
        if let Some(authoritative) =
            deterministic_category.filter(|kind| *kind != category && kind.requires_masking())
        {
            return ContextualDecision::Reclassify(authoritative);
        }
        if reserved {
            return ContextualDecision::Reject(Evidence::ReservedRange);
        }
        if completed_organization {
            return ContextualDecision::Review(Some(Evidence::CompletedOrganization));
        }
        // Reuse the pre-existing role grammar. A proved entire role-field value
        // is not a name. A generic role outside a field can still merit human
        // review; we do not infer non-sensitivity merely from a missing title.
        if category == Category::Person
            && !nominative_cue
            && restoration_boundary(source, span.start, span.end)
            && rules::generic_professional_role(surface, before)
        {
            let tail = after.trim_start_matches(|c: char| c.is_whitespace() && !c.is_control());
            let complete_value =
                tail.is_empty() || tail.starts_with(['\r', '\n', '\t', '|', ';', '.']);
            if rules::professional_role_field(before) && complete_value {
                return ContextualDecision::Reject(Evidence::ExplicitNonNominativeRole);
            }
            return ContextualDecision::Review(Some(Evidence::RoleRequiresReview));
        }
        match rules::validate_model(category, surface, before, after) {
            rules::ModelValidation::Accept => ContextualDecision::Accept,
            rules::ModelValidation::Review => ContextualDecision::Review(None),
            rules::ModelValidation::Reject => ContextualDecision::Reject(Evidence::RuleValidation),
        }
    }
}
