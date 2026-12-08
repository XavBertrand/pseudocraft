//! Diagnostic-only, occurrence-to-anchor proposals. No generic anchor union.
//! Each proposed edge must terminate at one independently observed anchor,
//! so neither an ambiguous occurrence nor a spelling match can be a bridge.
use super::{ByteSpan, Category, EvidenceState, EvidenceTrace, LocalFilter, TechnicalFit};
use crate::txt::{pseudonyms::explicit_person_gender, surface::canonical};
use regex::Regex;
use serde::Serialize;
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::LazyLock,
};

type Mention = (ByteSpan, Category);

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ShadowDisposition {
    Singleton,
    Preserved,
    Proposed,
    Ambiguous,
    RetainedForReview,
    AdditionalAbstention,
    InheritedUnverified,
}

#[derive(Clone, Debug, Serialize)]
pub struct ShadowDecision {
    pub span: ByteSpan,
    pub category: Category,
    pub disposition: ShadowDisposition,
    pub anchor: Option<ByteSpan>,
}

#[derive(Clone, Debug, Serialize)]
pub struct ShadowPlan {
    pub decisions: Vec<ShadowDecision>,
    pub explicit_incompatibilities: usize,
    pub soft_counterindications: usize,
    pub insufficient_evidence: usize,
    pub technical_blockers: usize,
    pub owners_with_multiple_anchors: usize,
    pub scoped_anchor_links: usize,
    pub restored_local_proposals: usize,
    pub inherited_unverified: usize,
    pub proposals_blocked_by_inherited_group: usize,
    pub reproposed_explicitly_incompatible: usize,
    pub reproposed_soft_counterindications: usize,
    pub reproposed_insufficient_evidence: usize,
    pub reproposed_technical_blockers: usize,
}

#[derive(Default)]
struct Facts {
    local: bool,
    passed: bool,
    corroborated: bool,
    direct_context: bool,
    positive_title: bool,
    disputed_title: bool,
    hard: bool,
    blocked: bool,
    offered: bool,
    compatible: bool,
    spelling: bool,
    legacy: bool,
    revoked: bool,
    independent_witness: bool,
    lexical_short_placeholder: bool,
}

impl Facts {
    fn soft(&self) -> bool {
        self.disputed_title && !self.positive_title
    }
    fn supports(&self) -> bool {
        self.corroborated && !self.disputed_title && !self.hard && !self.blocked
    }
}

/// A named role and an explicit, immediately adjacent case identifier provide
/// independently scoped support. A free-text name or mere proximity never does.
fn legal_referent(text: &str, span: ByteSpan) -> Option<(String, String)> {
    static EXPRESSIONS: LazyLock<[Regex; 2]> = LazyLock::new(|| {
        // Keep the scope clause-local and limit both fields. The same role may
        // occur in multiple cases; an explicit case key is mandatory.
        let role = r"(?P<role>[\p{L}][\p{L}'’ -]{1,39}?)";
        let case = r"(?P<case>[\p{L}\p{N}]+(?:[-/][\p{L}\p{N}]+){0,3})";
        [
            format!(r"(?i)(?:^|[.!?;] *)dans le dossier {case}, (?:une autre personne, )?(?:la|le|l['’]) *{role} +$"),
            format!(r"(?i)(?:^|[.!?;] *)(?:la|le|l['’]) *{role} du dossier {case}, *$"),
        ]
        .map(|pattern| Regex::new(&pattern).expect("fixed role patterns"))
    });
    let head = text.get(..span.start)?;
    let limit = head.len().saturating_sub(168);
    let start = (limit..=head.len()).find(|&at| head.is_char_boundary(at))?;
    let window = &head[start..];
    if window.contains('\n') || window.contains('\r') {
        return legal_referent_line(window.rsplit(['\n', '\r']).next()?, &EXPRESSIONS);
    }
    // A clipped window is not a trusted clause start.
    let window = if start == 0 {
        window
    } else {
        window.split_once(['.', '!', '?', ';'])?.1.trim_start()
    };
    legal_referent_line(window, &EXPRESSIONS)
}

fn legal_referent_line(window: &str, expressions: &[Regex; 2]) -> Option<(String, String)> {
    let caps = expressions.iter().find_map(|r| r.captures(window))?;
    let case = caps.name("case")?.as_str();
    let role = caps.name("role")?.as_str().trim();
    // Reject conjunctions that could point to several referents in a clause.
    if case.len() > 32
        || role.split_whitespace().count() > 4
        || role
            .split_whitespace()
            .any(|t| matches!(t.to_ascii_lowercase().as_str(), "et" | "ou"))
    {
        return None;
    }
    Some((canonical(case), canonical(role)))
}

impl EvidenceTrace {
    /// Build a separate analysis on the same captured production pass.
    /// No plan is returned for partial evidence or an incomplete occurrence set.
    pub fn shadow_plan(
        &self,
        text: &str,
        retained: &[(ByteSpan, Category, usize)],
        pending: &[(ByteSpan, Category)],
    ) -> Option<ShadowPlan> {
        if self.truncated {
            return None;
        }
        let mut recorded = BTreeMap::new();
        let mut anchors = BTreeMap::<_, BTreeSet<_>>::new();
        let mut person_owners = BTreeSet::new();
        let mut edges = BTreeMap::<Mention, BTreeMap<usize, Facts>>::new();
        for row in &self.events {
            let key = (row.span, row.category);
            if let EvidenceState::PlanRetained { group, anchor } = row.state {
                if recorded.insert(key, (group, row.owner)).is_some() {
                    return None;
                }
                if anchor {
                    if row.category == Category::Person {
                        person_owners.insert(row.owner);
                    }
                    anchors.entry(row.owner).or_default().insert(row.span);
                }
                continue;
            }
            let fact = edges.entry(key).or_default().entry(row.owner).or_default();
            match row.state {
                EvidenceState::Local {
                    filter,
                    current,
                    strong_anchor,
                    civil_title_matches,
                    occurrence_context,
                    historical,
                    reviewed,
                    ..
                } => {
                    fact.local = true;
                    fact.independent_witness |= current || historical || reviewed || strong_anchor;
                    fact.lexical_short_placeholder |= row.form == "full"
                        && filter == LocalFilter::ApplicabilityRejected
                        && !current
                        && !historical
                        && !reviewed
                        && !strong_anchor
                        && text
                            .get(row.span.start..row.span.end)
                            .is_some_and(|s| s.split_whitespace().count() == 1);
                    fact.passed |= filter == LocalFilter::Passed;
                    fact.positive_title |= civil_title_matches == Some(true);
                    fact.disputed_title |= civil_title_matches == Some(false);
                    // 'Passed' alone is a legacy filter, not positive evidence.
                    // A current qualifying anchor and an occurrence-specific witness
                    // are required; neither dictionary history nor spelling suffices.
                    let qualifying = filter == LocalFilter::Passed
                        && current
                        && strong_anchor
                        && !matches!(row.form, "full" | "reversed");
                    fact.direct_context |= qualifying && occurrence_context;
                    fact.corroborated |=
                        qualifying && (occurrence_context || civil_title_matches == Some(true));
                }
                EvidenceState::Review { technical_fit } => {
                    fact.hard |= matches!(
                        technical_fit,
                        TechnicalFit::ExplicitSeparation | TechnicalFit::SeparationAndConflict
                    );
                    fact.blocked |= matches!(
                        technical_fit,
                        TechnicalFit::AssignmentConflict
                            | TechnicalFit::SeparationAndConflict
                            | TechnicalFit::NoStagedBase
                    );
                    fact.offered |= technical_fit != TechnicalFit::NoStagedBase;
                    fact.compatible |= technical_fit == TechnicalFit::Compatible;
                }
                EvidenceState::LegacyProposed => fact.legacy = true,
                EvidenceState::LegacyRevoked => fact.revoked = true,
                EvidenceState::SpellingClaim => fact.spelling = true,
                EvidenceState::PlanRetained { .. } => unreachable!(),
            }
        }
        let mut sizes = BTreeMap::<_, usize>::new();
        let mut all = BTreeMap::new();
        for &(span, category, group) in retained {
            let key = (span, category);
            let &(recorded_group, owner) = recorded.get(&key)?;
            if recorded_group != group || all.insert(key, Some((group, owner))).is_some() {
                return None;
            }
            *sizes.entry((category, group)).or_default() += 1;
        }
        if all.len() != recorded.len() {
            return None;
        }
        for &key in pending {
            if all.insert(key, None).is_some() {
                return None;
            }
        }
        let mut plan = ShadowPlan {
            decisions: Vec::with_capacity(all.len()),
            explicit_incompatibilities: 0,
            soft_counterindications: 0,
            insufficient_evidence: 0,
            technical_blockers: 0,
            owners_with_multiple_anchors: anchors.values().filter(|v| v.len() > 1).count(),
            scoped_anchor_links: 0,
            restored_local_proposals: 0,
            inherited_unverified: 0,
            proposals_blocked_by_inherited_group: 0,
            reproposed_explicitly_incompatible: 0,
            reproposed_soft_counterindications: 0,
            reproposed_insufficient_evidence: 0,
            reproposed_technical_blockers: 0,
        };
        let single_anchor = |owner| {
            let members = anchors.get(&owner)?;
            (members.len() == 1).then(|| *members.first().expect("unique anchor"))
        };
        // A narrowly scoped exception to the one-anchor restriction. All
        // mentions in an owner must have explicit scopes before the owner can
        // be partitioned. Within a scope key, conflicting roles prevent links.
        // Never bridge two case keys, and never write these hypothetical
        // subgroups into the production dictionary.
        let mut scoped = BTreeMap::new();
        for (&owner, spans) in &anchors {
            if spans.len() < 2 || !person_owners.contains(&owner) {
                continue;
            }
            let Some(referents) = spans
                .iter()
                .map(|&s| legal_referent(text, s).map(|key| (key, s)))
                .collect::<Option<Vec<_>>>()
            else {
                continue;
            };
            let mut first = BTreeMap::new();
            let mut roles = BTreeMap::<_, BTreeSet<_>>::new();
            for ((case, role), span) in &referents {
                first.entry((case, role)).or_insert(*span);
                roles.entry(case).or_default().insert(role);
            }
            if roles.values().any(|r| r.len() != 1) {
                continue;
            }
            for ((case, role), span) in &referents {
                scoped.insert((owner, *span), first[&(case, role)]);
            }
        }
        for ((span, category), old) in all {
            let candidates = edges.get(&(span, category));
            let it = || candidates.into_iter().flatten();
            for (_, fact) in it() {
                let reproposed =
                    fact.spelling && fact.offered && fact.local && !fact.passed && !fact.legacy;
                if fact.hard {
                    plan.explicit_incompatibilities += 1;
                    plan.reproposed_explicitly_incompatible += usize::from(reproposed);
                } else if fact.blocked {
                    plan.technical_blockers += 1;
                    plan.reproposed_technical_blockers += usize::from(reproposed);
                } else if fact.soft() {
                    plan.soft_counterindications += 1;
                    plan.reproposed_soft_counterindications += usize::from(reproposed);
                } else if !fact.supports() {
                    plan.insufficient_evidence += 1;
                    plan.reproposed_insufficient_evidence += usize::from(reproposed);
                }
            }
            let mut supported = it().filter_map(|(&owner, fact)| {
                if fact.supports()
                    && (old.is_some_and(|(_, retained_owner)| owner == retained_owner)
                        || fact.compatible)
                {
                    single_anchor(owner)
                        .filter(|anchor| *anchor != span)
                        .map(|anchor| (owner, anchor))
                } else {
                    None
                }
            });
            let winner = supported.next().filter(|(owner, _)| {
                // A competing insufficient/technically-unrepresentable possibility
                // is not a negative fact. Civil-title discordance is only a counter-
                // indication: it may be set aside with independent local evidence,
                // never by relying on the matching title alone.
                supported.next().is_none()
                    && it().all(|(other, rival)| {
                        other == owner
                            || rival.hard
                            || (rival.lexical_short_placeholder
                                && !rival.independent_witness
                                && !rival.offered
                                && !anchors.contains_key(other))
                            || (rival.soft()
                                && candidates.and_then(|c| c.get(owner)).is_some_and(|f| {
                                    f.direct_context
                                        || (f.positive_title
                                            && f.legacy
                                            && f.revoked
                                            && rival.independent_witness
                                            && single_anchor(*other).is_some())
                                }))
                    })
            });
            let scoped_anchor = old
                .and_then(|(_, owner)| scoped.get(&(owner, span)).copied())
                .filter(|_| {
                    old.is_some_and(|(_, owner)| {
                        it().all(|(other, f)| {
                            if *other == owner {
                                !f.hard && !f.blocked && !f.disputed_title
                            } else {
                                f.hard
                            }
                        })
                    })
                });
            let (disposition, anchor) = match old {
                Some(_) if scoped_anchor == Some(span) => {
                    (ShadowDisposition::Singleton, scoped_anchor)
                }
                Some(_) if scoped_anchor.is_some() => {
                    plan.scoped_anchor_links += 1;
                    (ShadowDisposition::Preserved, scoped_anchor)
                }
                Some((_, owner)) if single_anchor(owner) == Some(span) => {
                    (ShadowDisposition::Singleton, Some(span))
                }
                Some((_, owner)) if winner.is_some_and(|(winner, _)| winner == owner) => (
                    ShadowDisposition::Preserved,
                    winner.map(|(_, anchor)| anchor),
                ),
                Some((group, _)) if sizes[&(category, group)] == 1 => {
                    (ShadowDisposition::Singleton, Some(span))
                }
                Some(_) => (ShadowDisposition::AdditionalAbstention, None),
                None if winner.is_some() => {
                    plan.restored_local_proposals +=
                        usize::from(winner.is_some_and(|(owner, _)| {
                            candidates
                                .and_then(|c| c.get(&owner))
                                .is_some_and(|f| f.revoked)
                        }));
                    (
                        ShadowDisposition::Proposed,
                        winner.map(|(_, anchor)| anchor),
                    )
                }
                None if it()
                    .filter(|(_, fact)| !fact.hard && !fact.soft())
                    .take(2)
                    .count()
                    > 1 =>
                {
                    (ShadowDisposition::Ambiguous, None)
                }
                None => (ShadowDisposition::RetainedForReview, None),
            };
            plan.decisions.push(ShadowDecision {
                span,
                category,
                disposition,
                anchor,
            });
        }
        Some(plan)
    }
}

impl EvidenceTrace {
    /// Risk-first overlay on the same legacy plan. Carrying unchanged legacy
    /// membership is not evidence that the occurrences belong together.
    /// No new edge can connect across inherited, unverified legacy relations.
    pub fn incremental_shadow(
        &self,
        text: &str,
        strict: &ShadowPlan,
        retained: &[(ByteSpan, Category, usize)],
    ) -> ShadowPlan {
        let baseline: BTreeMap<_, _> = retained.iter().map(|&(s, c, g)| ((s, c), (c, g))).collect();
        let owners: BTreeMap<_, _> = self
            .events
            .iter()
            .filter_map(|e| {
                matches!(e.state, EvidenceState::PlanRetained { .. })
                    .then_some(((e.span, e.category), e.owner))
            })
            .collect();
        let known_owners: BTreeSet<_> = owners.values().copied().collect();
        let full_anchors: BTreeSet<_> = self
            .events
            .iter()
            .filter_map(|e| {
                matches!(e.state, EvidenceState::PlanRetained { anchor: true, .. })
                    .then_some((e.span, e.category))
            })
            .collect();

        let mut group_scopes = BTreeMap::<_, BTreeSet<_>>::new();
        // Gender cues use only the explicit local title already recognized by the
        // engine, not a classifier or the name itself.
        let mut group_titles = BTreeMap::<_, (bool, bool)>::new();
        let mut rejected = BTreeSet::new();
        let mut passed = BTreeSet::new();
        let mut risks = BTreeSet::new();
        for e in &self.events {
            let key = (e.span, e.category);
            let Some(group) = baseline.get(&key) else {
                continue;
            };
            let own = owners.get(&key) == Some(&e.owner);
            match e.state {
                EvidenceState::PlanRetained { anchor: true, .. }
                    if e.category == Category::Person =>
                {
                    if let Some(scope) = legal_referent(text, e.span) {
                        group_scopes.entry(*group).or_default().insert(scope);
                    }
                    if let Some(gender) = text
                        .get(e.span.start..e.span.end)
                        .and_then(|surface| explicit_person_gender(text, e.span.start, surface))
                    {
                        use crate::txt::pseudonyms::GivenNameGender;
                        let titles = group_titles.entry(*group).or_default();
                        match gender {
                            GivenNameGender::Masculine => titles.0 = true,
                            GivenNameGender::Feminine => titles.1 = true,
                        }
                    }
                }
                EvidenceState::Local {
                    current,
                    historical,
                    reviewed,
                    strong_anchor,
                    filter,
                    civil_title_matches,
                    ..
                } => {
                    if own {
                        if filter == LocalFilter::Passed {
                            passed.insert(key);
                        }
                        if civil_title_matches == Some(false)
                            || (filter != LocalFilter::Passed
                                && (current || historical || reviewed))
                        {
                            rejected.insert(key);
                        }
                    } else if strong_anchor
                        && known_owners.contains(&e.owner)
                        && filter == LocalFilter::Passed
                        && (current || historical || reviewed)
                    {
                        risks.insert(key);
                    }
                }
                EvidenceState::LegacyRevoked if own => {
                    risks.insert(key);
                }
                EvidenceState::Review {
                    technical_fit:
                        TechnicalFit::ExplicitSeparation | TechnicalFit::SeparationAndConflict,
                } if own => {
                    risks.insert(key);
                }
                _ => {}
            }
        }
        let group_contested = |g| {
            group_scopes.get(&g).is_some_and(|s| s.len() > 1)
                || group_titles.get(&g).is_some_and(|&(a, b)| a && b)
        };
        risks.extend(rejected.difference(&passed).copied());

        let revoked: BTreeSet<_> = self
            .events
            .iter()
            .filter_map(|e| {
                matches!(e.state, EvidenceState::LegacyRevoked)
                    .then_some((e.span, e.category, e.owner))
            })
            .collect();
        let mut answer = strict.clone();
        let mut first = BTreeMap::new();
        let mut inherited_groups = BTreeSet::new();
        for d in &answer.decisions {
            let k = (d.span, d.category);
            if let Some(&group) = baseline.get(&k) {
                if group_contested(group) {
                    continue;
                }
                if d.disposition != ShadowDisposition::AdditionalAbstention || !risks.contains(&k) {
                    first.entry(group).or_insert(d.span);
                }
                if d.disposition == ShadowDisposition::AdditionalAbstention && !risks.contains(&k) {
                    inherited_groups.insert(group);
                }
            }
        }
        for d in &mut answer.decisions {
            let k = (d.span, d.category);
            if let Some(&group) = baseline.get(&k) {
                if group_contested(group) {
                    if group_titles.get(&group).is_some_and(|&(a, b)| a && b)
                        && d.disposition == ShadowDisposition::Preserved
                    {
                        if full_anchors.contains(&k) {
                            answer.scoped_anchor_links =
                                answer.scoped_anchor_links.saturating_sub(1);
                        }
                        d.disposition = ShadowDisposition::AdditionalAbstention;
                        d.anchor = None;
                    }
                    continue;
                }
                if d.disposition == ShadowDisposition::AdditionalAbstention {
                    if risks.contains(&k) {
                        continue;
                    }
                    d.disposition = ShadowDisposition::InheritedUnverified;
                    answer.inherited_unverified += 1;
                }
                d.anchor = first.get(&group).copied();
            } else if d.disposition == ShadowDisposition::Proposed
                && let Some(&group) = d.anchor.and_then(|a| baseline.get(&(a, d.category)))
            {
                if inherited_groups.contains(&group)
                    || group_titles.get(&group).is_some_and(|&(a, b)| a && b)
                {
                    if d.anchor
                        .and_then(|a| owners.get(&(a, d.category)))
                        .is_some_and(|&owner| revoked.contains(&(d.span, d.category, owner)))
                    {
                        answer.restored_local_proposals =
                            answer.restored_local_proposals.saturating_sub(1);
                    }
                    d.disposition = ShadowDisposition::RetainedForReview;
                    d.anchor = None;
                    answer.proposals_blocked_by_inherited_group += 1;
                } else if !group_contested(group) {
                    d.anchor = first.get(&group).copied().or(d.anchor);
                }
            }
        }
        answer
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::txt::identity_diagnostics::EvidenceEvent;

    const CAT: Category = Category::Person;
    fn span(i: usize) -> ByteSpan {
        ByteSpan {
            start: 10 * i,
            end: 10 * i + 5,
        }
    }
    fn event(i: usize, owner: usize, state: EvidenceState) -> EvidenceEvent {
        EvidenceEvent {
            span: span(i),
            category: CAT,
            owner,
            form: "surname",
            state,
        }
    }
    fn retained(i: usize, owner: usize, group: usize, anchor: bool) -> EvidenceEvent {
        event(i, owner, EvidenceState::PlanRetained { group, anchor })
    }
    fn local(i: usize, owner: usize, context: bool, filter: LocalFilter) -> EvidenceEvent {
        event(
            i,
            owner,
            EvidenceState::Local {
                filter,
                current: true,
                historical: false,
                reviewed: false,
                strong_anchor: true,
                civil_title_matches: None,
                occurrence_context: context,
            },
        )
    }
    fn review(i: usize, owner: usize, technical_fit: TechnicalFit) -> EvidenceEvent {
        event(i, owner, EvidenceState::Review { technical_fit })
    }

    #[test]
    fn only_a_proven_exclusion_can_remove_an_unresolved_rival() {
        let mut trace = EvidenceTrace {
            events: vec![
                retained(1, 1, 1, true),
                retained(2, 2, 2, true),
                local(3, 1, true, LocalFilter::Passed),
                review(3, 1, TechnicalFit::Compatible),
                local(3, 2, false, LocalFilter::ApplicabilityRejected),
                review(3, 2, TechnicalFit::Compatible),
                event(3, 2, EvidenceState::SpellingClaim),
            ],
            truncated: false,
        };
        let report = || [(span(1), CAT, 1), (span(2), CAT, 2)];
        let pending = [(span(3), CAT)];
        let result = trace.shadow_plan("", &report(), &pending).unwrap();
        assert_eq!(
            result.decisions[2].disposition,
            ShadowDisposition::Ambiguous
        );
        assert_eq!(result.reproposed_insufficient_evidence, 1);
        trace.events[5] = review(3, 2, TechnicalFit::ExplicitSeparation);
        let result = trace.shadow_plan("", &report(), &pending).unwrap();
        assert_eq!(result.decisions[2].disposition, ShadowDisposition::Proposed);
        assert_eq!(result.decisions[2].anchor, Some(span(1)));
        assert_eq!(result.reproposed_explicitly_incompatible, 1);
    }

    #[test]
    fn no_transitive_bridge_and_no_spelling_only_homonym_merge() {
        let trace = EvidenceTrace {
            events: vec![
                retained(1, 1, 1, true),
                retained(2, 2, 2, true),
                retained(3, 2, 2, true),
                retained(4, 1, 1, false),
                local(4, 1, true, LocalFilter::Passed),
                local(5, 1, true, LocalFilter::Passed),
                local(5, 2, true, LocalFilter::Passed),
                review(5, 1, TechnicalFit::Compatible),
                review(5, 2, TechnicalFit::Compatible),
            ],
            truncated: false,
        };
        let legacy = [
            (span(1), CAT, 1),
            (span(2), CAT, 2),
            (span(3), CAT, 2),
            (span(4), CAT, 1),
        ];
        let plan = trace.shadow_plan("", &legacy, &[(span(5), CAT)]).unwrap();
        assert_eq!(
            plan.decisions[1].disposition,
            ShadowDisposition::AdditionalAbstention
        );
        assert_eq!(
            plan.decisions[2].disposition,
            ShadowDisposition::AdditionalAbstention
        );
        assert_eq!(plan.decisions[3].disposition, ShadowDisposition::Preserved);
        assert_eq!(plan.decisions[3].anchor, Some(span(1)));
        assert_eq!(plan.decisions[4].disposition, ShadowDisposition::Ambiguous);
    }

    #[test]
    fn actual_case_and_role_are_required_and_do_not_create_cross_case_paths() {
        let text = concat!(
            "Dans le dossier RG-17, la représentante Zoé Valmere intervient. ",
            "Dans le dossier RG-31, la cliente Zoé Valmere confirme. ",
            "La représentante du dossier RG-17, Zoé Valmere, précise. ",
            "La cliente du dossier RG-31, Zoé Valmere, répond."
        );
        let spans: Vec<_> = text
            .match_indices("Zoé Valmere")
            .map(|(start, name)| ByteSpan {
                start,
                end: start + name.len(),
            })
            .collect();
        let legacy: Vec<_> = spans.iter().map(|&s| (s, CAT, 1)).collect();
        let trace = EvidenceTrace {
            truncated: false,
            events: spans
                .iter()
                .map(|&span| EvidenceEvent {
                    span,
                    category: CAT,
                    owner: 1,
                    form: "full",
                    state: EvidenceState::PlanRetained {
                        group: 1,
                        anchor: true,
                    },
                })
                .collect(),
        };
        let report = trace.shadow_plan(text, &legacy, &[]).unwrap();
        assert_eq!(report.scoped_anchor_links, 2);
        let anchors: Vec<_> = report.decisions.iter().map(|d| d.anchor).collect();
        assert_eq!(
            anchors,
            vec![
                Some(spans[0]),
                Some(spans[1]),
                Some(spans[0]),
                Some(spans[1])
            ]
        );
        let overlay = trace.incremental_shadow(text, &report, &legacy);
        assert_eq!(
            overlay
                .decisions
                .iter()
                .map(|d| d.anchor)
                .collect::<Vec<_>>(),
            anchors
        );
        // A missing scope blocks all attempted grouping for this owner.
        let bare = text.replace("du dossier RG-31", &" ".repeat("du dossier RG-31".len()));
        assert_eq!(bare.len(), text.len());
        let report = trace.shadow_plan(&bare, &legacy, &[]).unwrap();
        assert_eq!(report.scoped_anchor_links, 0);
        assert!(report.decisions.iter().all(|d| d.anchor.is_none()));
    }

    #[test]
    fn overlay_does_not_add_a_bridge_through_an_unverified_legacy_group() {
        let trace = EvidenceTrace {
            truncated: false,
            events: vec![
                retained(1, 1, 1, true),
                retained(2, 1, 1, false),
                local(3, 1, true, LocalFilter::Passed),
                review(3, 1, TechnicalFit::Compatible),
            ],
        };
        let legacy = [(span(1), CAT, 1), (span(2), CAT, 1)];
        let strict = trace.shadow_plan("", &legacy, &[(span(3), CAT)]).unwrap();
        assert_eq!(strict.decisions[2].disposition, ShadowDisposition::Proposed);
        let got = trace.incremental_shadow("", &strict, &legacy);
        assert_eq!(
            got.decisions[1].disposition,
            ShadowDisposition::InheritedUnverified
        );
        assert_eq!(
            got.decisions[2].disposition,
            ShadowDisposition::RetainedForReview
        );
        assert!(got.decisions[2].anchor.is_none());
        assert_eq!(got.proposals_blocked_by_inherited_group, 1);
    }

    #[test]
    fn overlay_does_not_inherit_a_locally_rejected_assignment() {
        let trace = EvidenceTrace {
            truncated: false,
            events: vec![
                retained(1, 1, 1, true),
                retained(2, 1, 1, false),
                local(2, 1, false, LocalFilter::ApplicabilityRejected),
            ],
        };
        let legacy = [(span(1), CAT, 1), (span(2), CAT, 1)];
        let strict = trace.shadow_plan("", &legacy, &[]).unwrap();
        let got = trace.incremental_shadow("", &strict, &legacy);
        assert_eq!(
            got.decisions[1].disposition,
            ShadowDisposition::AdditionalAbstention
        );
    }

    #[test]
    fn incomplete_or_wrong_plan_is_not_qualified() {
        let mut trace = EvidenceTrace {
            events: vec![retained(1, 1, 7, true)],
            truncated: true,
        };
        assert!(trace.shadow_plan("", &[(span(1), CAT, 7)], &[]).is_none());
        trace.truncated = false;
        assert!(trace.shadow_plan("", &[(span(1), CAT, 8)], &[]).is_none());
    }
}
