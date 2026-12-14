//! Deterministic alternatives to the incumbent geometry. Model outputs supply
//! hypotheses, not votes. An edit must bring independent documentary proof.
use std::collections::{BTreeMap, BTreeSet};

use crate::{
    Document, Kind, Mention, NativeEvidence, Observation, Source, Span, business_category,
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ProposalReason {
    DistinctDocumentRoles,
    DocumentedCategory,
    DocumentedOrganizationBounds,
    ContextualRecovery,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ProposalDecision {
    pub previous: Option<Span>,
    pub documentary_spans: Vec<Span>,
    pub corroboration: Option<Corroboration>,
    pub reason: ProposalReason,
}

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
struct Reading {
    span: Span,
    category: Category,
}

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
enum Category {
    Person,
    Organization,
}

impl Category {
    fn from_label(label: &str) -> Option<Self> {
        match business_category(label) {
            "person" => Some(Self::Person),
            "organization" => Some(Self::Organization),
            _ => None,
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::Person => "person",
            Self::Organization => "organization",
        }
    }

    fn kind(self) -> Kind {
        match self {
            Self::Person => Kind::Person,
            Self::Organization => Kind::Organization,
        }
    }
}

/// A text role is keyed by the occurrence and the grammatical cue,
/// not by a window or an observation from the detector.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct Attestation {
    pub occurrence: Span,
    pub kernel: Span,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Corroboration {
    pub source: Attestation,
    pub target: Attestation,
}

impl Corroboration {
    fn new(source: Attestation, target: Attestation) -> Option<Self> {
        (!intersects(source.occurrence, target.occurrence)
            && !intersects(source.kernel, target.kernel)
            && !intersects(source.occurrence, target.kernel)
            && !intersects(source.kernel, target.occurrence))
        .then_some(Self { source, target })
    }
}

type Anchors = BTreeMap<String, BTreeMap<Category, BTreeSet<Attestation>>>;

#[derive(Clone)]
struct Proposal {
    parts: Vec<Reading>,
    proof: Vec<Span>,
    pair: Option<Corroboration>,
    reason: ProposalReason,
}

pub(crate) struct EvidenceIndex<'doc> {
    pub(crate) context: crate::admission::LegalContext<'doc>,
    readings: Vec<Reading>,
    independent: Vec<Span>,
    anchors: Anchors,
    recovery_anchors: Anchors,
}

impl<'doc> EvidenceIndex<'doc> {
    pub(crate) fn new(
        doc: &'doc Document,
        projected: &[Observation<'_>],
        native: &[NativeEvidence<'_>],
        raw: &[Observation<'_>],
    ) -> Self {
        let all = projected
            .iter()
            .chain(native.iter().map(|n| &n.observation))
            .chain(raw);
        let mut readings = BTreeSet::new();
        let mut independent = Vec::new();
        for row in all {
            if row.source != Source::Neural {
                independent.push(row.span);
            } else if let Some(category) = row.label.as_deref().and_then(Category::from_label) {
                readings.insert(Reading {
                    span: row.span,
                    category,
                });
            }
        }
        let mut anchors = Anchors::new();
        let mut recovery_anchors = Anchors::new();
        for reading in &readings {
            let direct = direct_role(doc, *reading);
            let Some(proof) = direct.or_else(|| qualified_local_form(doc, *reading)) else {
                continue;
            };
            let Ok(value) = doc.slice(reading.span) else {
                continue;
            };
            let mut forms = vec![value];
            if reading.category == Category::Person {
                let tokens: Vec<_> = value.split_whitespace().collect();
                if let [first, .., last] = tokens.as_slice() {
                    if name_token(first, false) {
                        forms.push(first);
                    }
                    if name_token(last, false) {
                        forms.push(last);
                    }
                }
            }
            for form in forms {
                let form = form.to_lowercase();
                if let Some(direct) = direct {
                    anchors
                        .entry(form.clone())
                        .or_default()
                        .entry(reading.category)
                        .or_default()
                        .insert(Attestation {
                            occurrence: reading.span,
                            kernel: direct,
                        });
                }
                recovery_anchors
                    .entry(form)
                    .or_default()
                    .entry(reading.category)
                    .or_default()
                    .insert(Attestation {
                        occurrence: reading.span,
                        kernel: proof,
                    });
            }
        }
        Self {
            context: crate::admission::LegalContext::new(doc.text()),
            readings: readings.into_iter().collect(),
            independent,
            anchors,
            recovery_anchors,
        }
    }

    fn within(&self, span: Span) -> impl Iterator<Item = Reading> + '_ {
        let from = self.readings.partition_point(|r| r.span.start < span.start);
        self.readings[from..]
            .iter()
            .copied()
            .take_while(move |r| r.span.start < span.end)
            .filter(move |r| r.span.end <= span.end)
    }

    fn independent_overlap(&self, span: Span) -> bool {
        self.independent.iter().any(|&s| intersects(s, span))
    }

    fn candidates<'a>(
        doc: &Document,
        reading: Reading,
        anchors: &'a Anchors,
    ) -> Option<&'a BTreeSet<Attestation>> {
        let categories = anchors.get(&doc.slice(reading.span).ok()?.to_lowercase())?;
        if categories.len() != 1 {
            return None;
        }
        categories.get(&reading.category)
    }

    fn anchor(&self, doc: &Document, reading: Reading) -> Option<Span> {
        Self::candidates(doc, reading, &self.anchors)?
            .iter()
            .find(|a| {
                !intersects(a.occurrence, reading.span) && !intersects(a.kernel, reading.span)
            })
            .map(|a| a.kernel)
    }

    fn recovery_proof(
        &self,
        doc: &Document,
        reading: Reading,
        kernel: Span,
    ) -> Option<Corroboration> {
        Self::candidates(doc, reading, &self.recovery_anchors)?
            .iter()
            .find_map(|&source| {
                Corroboration::new(
                    source,
                    Attestation {
                        occurrence: reading.span,
                        kernel,
                    },
                )
            })
    }
    // Only independently attested input forms become search hints.
    // Previously recovered forms cannot become new authorities.
    fn known_forms_at(&self, doc: &Document) -> BTreeSet<Reading> {
        let mut found = BTreeSet::new();
        let mut at = 0;
        for line in doc.text().split_inclusive('\n') {
            let mut range = None;
            let mut tokens = Vec::new();
            for (i, c) in line.char_indices() {
                let in_word =
                    c.is_alphabetic() || matches!(c, '-' | '\'' | '’' | '\u{0300}'..='\u{036f}');
                if in_word {
                    range.get_or_insert(i);
                } else if let Some(start) = range.take() {
                    tokens.push((start, i));
                }
            }
            if let Some(start) = range {
                tokens.push((start, line.len()));
            }
            for (i, &(s, e)) in tokens.iter().enumerate() {
                if !line[s..e].starts_with(char::is_uppercase) {
                    continue;
                }
                for &(_, end) in tokens.iter().skip(i).take(10) {
                    let source = &line[s..end];
                    if source.chars().any(|c| {
                        !c.is_alphabetic()
                            && !c.is_whitespace()
                            && !matches!(c, '-' | '\'' | '’' | '\u{0300}'..='\u{036f}')
                    }) {
                        break;
                    }
                    let Some(categories) = self.recovery_anchors.get(&source.to_lowercase()) else {
                        continue;
                    };
                    if categories.len() != 1 {
                        continue;
                    }
                    let Some(category) = categories.keys().next().copied() else {
                        continue;
                    };
                    if let Ok(span) = doc.span(at + s, at + end) {
                        found.insert(Reading { span, category });
                    }
                }
            }
            at += line.len();
        }
        found
    }
}

fn intersects(a: Span, b: Span) -> bool {
    a.start < b.end && b.start < a.end
}

fn name_token(token: &str, allow_initial: bool) -> bool {
    let core = if allow_initial {
        token.strip_suffix('.').unwrap_or(token)
    } else {
        token
    };
    let valid_chars = core
        .chars()
        .all(|c| c.is_alphabetic() || matches!(c, '-' | '\'' | '’'));
    core.starts_with(char::is_uppercase)
        && core.ends_with(char::is_alphabetic)
        && valid_chars
        && if core != token {
            core.chars().count() == 1
        } else {
            core.chars().count() > 1
        }
}

fn person_form(s: &str) -> bool {
    let tokens: Vec<_> = s.split_whitespace().collect();
    (1..=5).contains(&tokens.len())
        && tokens.last().is_some_and(|s| name_token(s, false))
        && tokens.first().is_some_and(|s| name_token(s, true))
        && tokens.iter().all(|s| {
            name_token(s, true) || matches!(*s, "de" | "du" | "des" | "le" | "la" | "van" | "von")
        })
        && !s.contains(['\n', '\r'])
}

fn organization_form(s: &str) -> bool {
    let tokens: Vec<_> = s.split_whitespace().collect();
    (2..=10).contains(&tokens.len())
        && tokens.first().is_some_and(|s| name_token(s, false))
        && tokens.last().is_some_and(|s| name_token(s, false))
        && tokens.iter().all(|s| {
            name_token(s, false)
                || ["d'", "d’", "l'", "l’"].iter().any(|prefix| {
                    s.strip_prefix(prefix)
                        .is_some_and(|tail| name_token(tail, false))
                })
                || matches!(
                    *s,
                    "de" | "du" | "des" | "la" | "le" | "les" | "et" | "d’" | "d'"
                )
        })
        && !s.contains(['\n', '\r'])
}

fn complete(doc: &Document, span: Span) -> bool {
    let joins = |c: char| {
        c.is_alphanumeric()
            || matches!(
                c,
                '-' | '\'' | '’' | '_' | '\u{200c}' | '\u{200d}' | '\u{0300}'..='\u{036f}'
            )
    };
    !doc.text()[..span.start]
        .chars()
        .next_back()
        .is_some_and(joins)
        && !doc.text()[span.end..].chars().next().is_some_and(joins)
}

fn context(doc: &Document, span: Span) -> (usize, &str, &str) {
    let left = doc.text()[..span.start]
        .rsplit('\n')
        .next()
        .unwrap_or_default();
    let right = doc.text()[span.end..]
        .split('\n')
        .next()
        .unwrap_or_default();
    (span.start - left.len(), left, right)
}

fn direct_role(doc: &Document, reading: Reading) -> Option<Span> {
    let s = doc.slice(reading.span).ok()?;
    if !complete(doc, reading.span) {
        return None;
    }
    let (_, left, right) = context(doc, reading.span);
    let prefix = left.trim_end();
    let raw_role = prefix.split_whitespace().next_back().unwrap_or_default();
    let role = raw_role.to_lowercase();
    let offset = prefix.len() - raw_role.len();
    if reading.category == Category::Person
        && person_form(s)
        && matches!(
            role.as_str(),
            "m." | "mme"
                | "mme."
                | "mlle"
                | "mlle."
                | "monsieur"
                | "madame"
                | "mademoiselle"
                | "me"
                | "me."
                | "maître"
        )
        && left.ends_with(char::is_whitespace)
    {
        return doc
            .span(reading.span.start - left.len() + offset, reading.span.end)
            .ok();
    }
    let next = right.trim_start().to_lowercase();
    if reading.category == Category::Organization
        && organization_form(s)
        && (legal_form(s)
            || next.starts_with("intervient comme organisme ")
            || matches!(
                role.as_str(),
                "société" | "association" | "fondation" | "entreprise"
            ) && left.ends_with(char::is_whitespace))
    {
        return doc.span(reading.span.start, reading.span.end).ok();
    }
    None
}

fn legal_form(s: &str) -> bool {
    matches!(
        s.split_whitespace().next(),
        Some(
            "Société"
                | "Association"
                | "Fondation"
                | "Entreprise"
                | "SAS"
                | "SARL"
                | "SASU"
                | "SCI"
        )
    )
}

fn split_proposals(doc: &Document, index: &EvidenceIndex, original: Span) -> Vec<Proposal> {
    let candidates: Vec<_> = index
        .within(original)
        .filter(|r| r.span != original && complete(doc, r.span))
        .collect();
    // Bound comparison within an unusually dense overlap neighbourhood.
    // Abstain rather than choosing an incomplete set.
    if candidates.len() > 24 {
        return Vec::new();
    }
    let mut alternatives = Vec::new();
    for &a in &candidates {
        if a.span.start != original.start {
            continue;
        }
        for &b in &candidates {
            if b.span.end != original.end || a.span.end >= b.span.start {
                continue;
            }
            let gap = doc
                .span(a.span.end, b.span.start)
                .expect("validated ordered points");
            let separator = doc.slice(gap).expect("validated");
            if let Some(mut proof) = split_proof(doc, index, a, b, separator) {
                proof.push(gap);
                alternatives.push(Proposal {
                    parts: vec![a, b],
                    proof,
                    pair: None,
                    reason: ProposalReason::DistinctDocumentRoles,
                });
            }
        }
    }
    alternatives
}

fn split_proof(
    doc: &Document,
    index: &EvidenceIndex,
    a: Reading,
    b: Reading,
    gap: &str,
) -> Option<Vec<Span>> {
    let left = doc.slice(a.span).ok()?;
    let right = doc.slice(b.span).ok()?;
    let separator = gap.trim().to_lowercase();
    if gap.contains(['\n', '\r'])
        || gap.chars().count() > 45
        || !gap.chars().all(|c| !c.is_numeric())
    {
        return None;
    }
    if a.category == Category::Person
        && person_form(left)
        && b.category == Category::Organization
        && organization_form(right)
    {
        let proof = direct_role(doc, b).or_else(|| index.anchor(doc, b));
        if separator == ", pour" && left.split_whitespace().count() >= 2 {
            // The explicit representation preposition distinguishes the
            // natural person from the represented body; no identity is set.
            return Some(proof.into_iter().collect());
        }
        if separator == "et"
            && legal_form(right)
            && (left.split_whitespace().count() >= 2 || index.anchor(doc, a).is_some())
            && ["ont ", "sont "]
                .iter()
                .any(|verb| context(doc, b.span).2.trim_start().starts_with(verb))
        {
            return Some(proof.into_iter().chain(index.anchor(doc, a)).collect());
        }
        let proposed_body = direct_role(doc, b)
            .or_else(|| qualified_local_form(doc, b))
            .or_else(|| documentary_pair(doc, index, b).map(|p| p.source.kernel));
        if separator == ","
            && proposed_body.is_some()
            && person_form(left)
            && (qualified_local_form(doc, a).is_some()
                || index
                    .recovery_proof(doc, a, doc.span(a.span.end, b.span.start).ok()?)
                    .is_some())
        {
            return Some(proposed_body.into_iter().collect());
        }
        if separator == "et"
            && let Some(kernel) = coordination_kernel(doc, a.span)
            && kernel.end > b.span.end
            && !right.split_whitespace().any(|w| w == "et")
            && let Some(pair) = index.recovery_proof(doc, a, kernel)
            && (organizational_designator(right) || proposed_body.is_some())
        {
            // Complete agreed subject coordination, never the word 'et'
            // inside a single compound organization.
            return Some(vec![pair.source.kernel, kernel]);
        }
        if separator == "," && left.split_whitespace().count() >= 2 && proof.is_some() {
            return Some(proof.into_iter().collect());
        }
    }
    if a.category != Category::Person
        || b.category != Category::Person
        || !person_form(left)
        || !person_form(right)
    {
        return None;
    }
    let right_proof = direct_role(doc, b).or_else(|| index.anchor(doc, b));
    if let Some(proof) = clause_transition(doc, index, a, b, gap) {
        return Some(proof);
    }
    if separator == ","
        && let (Some(left), Some(right)) = (document_agent(doc, a), document_actor(doc, index, b))
    {
        return Some(vec![left, right]);
    }
    // Either an explicit local title after a completed clause, or a clear
    // sentence boundary with fully parsed names and a lexical documentary cue.
    let starts_new_clause = separator.starts_with('.')
        || gap
            .trim()
            .strip_prefix('(')
            .and_then(|s| s.split_once(")."))
            .is_some_and(|(role, _)| {
                !role.is_empty()
                    && role
                        .chars()
                        .all(|c| c.is_lowercase() || c.is_whitespace() || c == '-')
            });
    let following = separator.rsplit('.').next().unwrap_or_default().trim();
    let just_bridge = matches!(following, "" | "la note de");
    if (starts_new_clause
        && just_bridge
        && left.split_whitespace().count() >= 2
        && right.split_whitespace().count() >= 2
        && (right_proof.is_some() || index.anchor(doc, a).is_some()))
        || (separator == ","
            && left.split_whitespace().count() >= 2
            && right.split_whitespace().count() >= 2
            && index.anchor(doc, a).is_some()
            && right_proof.is_some())
    {
        return Some(
            right_proof
                .into_iter()
                .chain(index.anchor(doc, a))
                .collect(),
        );
    }
    None
}

/// Narrow clause transitions where all bytes between the readings have
/// a syntactic interpretation, not a blanket "drop the middle" operation.
fn clause_transition(
    doc: &Document,
    index: &EvidenceIndex<'_>,
    left: Reading,
    right: Reading,
    gap: &str,
) -> Option<Vec<Span>> {
    let (closing, opening) = gap.split_once('.')?;
    if opening.contains([';', '!', '?', '/', '(', ')', ':']) {
        return None;
    }
    let previous = closing.trim();
    let next = opening.trim().trim_end_matches('.').to_lowercase();
    let title = matches!(
        next.as_str(),
        "m" | "me" | "mme" | "mlle" | "madame" | "monsieur" | "maître"
    );
    let opening_ok = next.is_empty()
        || title
        || matches!(
            next.as_str(),
            "la note de" | "le courrier de" | "la déclaration de"
        );
    if !opening_ok {
        return None;
    }
    let word = |c: char| c.is_alphabetic() || c.is_whitespace() || matches!(c, '-' | '\'' | '’');
    if !(previous.is_empty()
        || previous
            .strip_prefix('(')
            .and_then(|x| x.strip_suffix(')'))
            .is_some_and(|x| {
                x.chars().all(|c| word(c) && !c.is_uppercase())
                    && matches!(
                        x,
                        "régisseur"
                            | "régisseuse"
                            | "rapporteur"
                            | "rapporteure"
                            | "témoin"
                            | "greffier"
                            | "greffière"
                            | "expert"
                            | "experte"
                            | "représentant"
                            | "représentante"
                            | "mandataire"
                    )
            })
        || title
            && matches!(
                previous,
                "ne vaut pas accord"
                    | "ne vaut pas renonciation"
                    | "ne constitue pas un accord"
                    | "n’a pas signé"
                    | "n'a pas signé"
            ))
    {
        return None;
    }
    let left_role = document_agent(doc, left)
        .or_else(|| direct_role(doc, left))
        .or_else(|| qualified_local_form(doc, left))
        .or_else(|| documentary_pair(doc, index, left).map(|p| p.source.kernel))
        .or_else(|| {
            index
                .recovery_proof(doc, left, doc.span(left.span.end, right.span.start).ok()?)
                .map(|p| p.source.kernel)
        })?;
    let right_role = direct_role(doc, right)
        .or_else(|| qualified_local_form(doc, right))
        .or_else(|| documentary_pair(doc, index, right).map(|p| p.source.kernel))
        .or_else(|| document_actor(doc, index, right))?;
    Some(vec![left_role, right_role])
}

fn document_agent(doc: &Document, reading: Reading) -> Option<Span> {
    let (line, left, _) = context(doc, reading.span);
    let prefix = left.trim_end();
    let core = prefix.strip_suffix(" par")?;
    let verb = core.split_whitespace().next_back()?;
    if !matches!(
        verb.to_lowercase().as_str(),
        "visé"
            | "visée"
            | "transmis"
            | "transmise"
            | "signé"
            | "signée"
            | "adressé"
            | "adressée"
            | "établi"
            | "établie"
            | "approuvé"
            | "approuvée"
    ) {
        return None;
    }
    let value = doc.slice(reading.span).ok()?;
    (person_form(value) && value.split_whitespace().count() >= 2)
        .then(|| {
            doc.span(line + core.len() - verb.len(), line + prefix.len())
                .ok()
        })
        .flatten()
}

fn document_actor(doc: &Document, index: &EvidenceIndex<'_>, reading: Reading) -> Option<Span> {
    let (_, left, right) = context(doc, reading.span);
    let end = left.trim_end();
    if !(end.is_empty() || end.ends_with(['.', ',', ';', ':'])) {
        return None;
    }
    let text = doc.slice(reading.span).ok()?;
    if !person_form(text) || text.split_whitespace().count() < 2 {
        return None;
    }
    let right = right.trim_start();
    let clause = right.chars().take(100).collect::<String>();
    let verb = clause
        .strip_prefix(", pour ")
        .and_then(|rep| rep.split_once(','))
        .and_then(|(body, after)| organization_form(body).then_some(after.trim_start()))
        .unwrap_or(&clause);
    let predicate = verb.split_whitespace().next()?;
    if !matches!(
        predicate,
        "déclare"
            | "confirme"
            | "soutient"
            | "précise"
            | "distingue"
            | "conteste"
            | "signe"
            | "atteste"
            | "présente"
    ) {
        return None;
    }
    let start = reading.span.end + context(doc, reading.span).2.len() - right.len();
    let pos = right.find(predicate)?;
    let kernel = doc.span(start + pos, start + pos + predicate.len()).ok()?;
    index.recovery_proof(doc, reading, kernel).map(|_| kernel)
}

// A grammatical role is not a detection. A repeated spelling by itself
// does not transfer a category; the target occurrence must also support it.
fn role_compatible(doc: &Document, reading: Reading) -> Option<Span> {
    let (line, left, right) = context(doc, reading.span);
    let s = doc.slice(reading.span).ok()?;
    if !complete(doc, reading.span) {
        return None;
    }
    let before = left.trim_end().to_lowercase();
    let after = right.trim_start().to_lowercase();
    let inside_org = [
        "société",
        "groupe",
        "commune",
        "ville",
        "association",
        "cour",
        "tribunal",
        "établissement",
        "agence",
        "service",
        "fondation",
        "entreprise",
    ]
    .iter()
    .any(|head| {
        before
            .split(|c: char| !c.is_alphabetic())
            .filter(|x| !x.is_empty())
            .rev()
            .take(2)
            .any(|w| w == *head)
    });
    let before_word = |pattern: &str| {
        before
            .strip_suffix(pattern)
            .is_some_and(|p| p.is_empty() || p.ends_with(|c: char| !c.is_alphanumeric()))
    };
    let verbal = |patterns: &[&str]| patterns.iter().any(|verb| after.starts_with(verb));
    let roles: &[&str] = match reading.category {
        Category::Person
            if person_form(s)
                && !inside_org
                && !matches!(
                    s.to_lowercase().as_str(),
                    "m" | "me" | "mme" | "mlle" | "maître" | "madame" | "monsieur" | "mademoiselle"
                ) =>
        {
            &[
                "signé par",
                "signée par",
                "note de",
                "adressé à",
                "adressée à",
                "transmis à",
                "transmise à",
                "remis à",
                "remise à",
                "par l'intermédiaire de",
                "par l’intermédiaire de",
            ]
        }
        Category::Organization if organization_form(s) => &[
            "pour",
            "avis de",
            "siège de",
            "agence de",
            "établi par",
            "établie par",
            "communiqué par",
            "communiquée par",
        ],
        _ => return None,
    };
    if let Some(role) = roles.iter().find(|r| before_word(r)) {
        let end = line + left.trim_end().len();
        return doc.span(end.checked_sub(role.len())?, end).ok();
    }
    if reading.category == Category::Organization && inside_org {
        return doc
            .span(
                line + left
                    .trim_end()
                    .char_indices()
                    .rev()
                    .nth(20)
                    .map_or(0, |(i, _)| i),
                line + left.trim_end().len(),
            )
            .ok();
    }
    if !(before.is_empty() || before.ends_with([',', ';', ':', '.', '—'])) {
        return None;
    }
    let predicates: &[&str] = if reading.category == Category::Person {
        &[
            "déclare ",
            "affirme ",
            "soutient ",
            "maintient ",
            "demande ",
            "confirme ",
            "répond ",
            "communique ",
            "annexe ",
            "transmet ",
            "signe ",
            "précise ",
        ]
    } else {
        &[
            "classe ",
            "a confirmé ",
            "reçoit ",
            "a transmis ",
            "intervient ",
            "ne conteste ",
        ]
    };
    if let Some(verb) = predicates.iter().find(|p| verbal(&[p])) {
        let start = reading.span.end + right.len() - right.trim_start().len();
        return doc.span(start, start + verb.trim_end().len()).ok();
    }
    (reading.category == Category::Person && s.split_whitespace().count() == 1)
        .then(|| coordination_kernel(doc, reading.span))
        .flatten()
}

/// Initial singular actor + explicit (unmodelled) organizational constituent
/// and an inflected plural predicate. The whole region is the proof kernel;
/// a lexical 'et' or a plural word elsewhere is not sufficient.
fn coordination_kernel(doc: &Document, first: Span) -> Option<Span> {
    let (_, _, right) = context(doc, first);
    let tail = right.trim_start_matches([' ', '\t', '\u{a0}', '\u{202f}']);
    let rest = tail.strip_prefix("et ")?;
    let tokens: Vec<_> = rest.split_whitespace().take(13).collect();
    for (i, pair) in tokens.windows(2).enumerate() {
        let [aux, act] = pair else { continue };
        if !matches!(
            (*aux, *act),
            (
                "ont",
                "signé" | "visé" | "déposé" | "adressé" | "transmis" | "confirmé" | "présenté"
            ) | (
                "sont",
                "intervenus" | "intervenues" | "présents" | "présentes"
            )
        ) {
            continue;
        }
        let start = first.end + right.len() - rest.len();
        let noun_end = rest.find(&format!(" {aux} {act}"))?;
        let second = rest.get(..noun_end)?;
        if i < 2
            || !organization_form(second)
            || !organizational_designator(second)
            || second.split_whitespace().any(|w| w == "et")
        {
            return None;
        }
        let end = start + noun_end + 2 + aux.len() + act.len();
        return doc.span(first.end + right.len() - tail.len(), end).ok();
    }
    None
}

// Two textual signals, not two model rows: a multipart nominative
// construction with a hyphenated patronymic, functioning locally as actor
// or recipient. This can nominate review, never assign an identity.
fn qualified_local_form(doc: &Document, reading: Reading) -> Option<Span> {
    let value = doc.slice(reading.span).ok()?;
    match reading.category {
        Category::Person
            if person_form(value)
                && !organizational_designator(value)
                && value.split_whitespace().count() >= 2
                && value.split_whitespace().next_back().is_some_and(|last| {
                    last.contains('-') && last.split('-').all(|part| name_token(part, false))
                }) =>
        {
            let (_, _, right) = context(doc, reading.span);
            // Reject an explicit legal form following a personal-looking name.
            if right.split_whitespace().next().is_some_and(legal_form) {
                return None;
            }
            role_compatible(doc, reading)
        }
        Category::Organization
            if organization_form(value)
                && organizational_designator(value)
                && value.split_whitespace().count() >= 3 =>
        {
            role_compatible(doc, reading)
        }
        _ => None,
    }
}

pub(crate) fn recover(
    doc: &Document,
    index: &EvidenceIndex<'_>,
    mentions: &mut Vec<Mention>,
    raw: &[Observation<'_>],
) {
    let mut readings = index.known_forms_at(doc);
    readings.extend(index.readings.iter().copied());
    let mut hypotheses = Vec::new();
    for reading in readings {
        let span = reading.span;
        if index.independent_overlap(span) || mentions.iter().any(|m| intersects(m.span, span)) {
            continue;
        }
        let (proof, pair) = if let Some(local) =
            direct_role(doc, reading).or_else(|| qualified_local_form(doc, reading))
        {
            (vec![local], None)
        } else if let Some(pair) = role_compatible(doc, reading)
            .and_then(|local| index.recovery_proof(doc, reading, local))
        {
            (vec![pair.source.kernel, pair.target.kernel], Some(pair))
        } else {
            continue;
        };
        hypotheses.push((reading, (proof, pair)));
    }
    let dominated: BTreeSet<_> = hypotheses
        .iter()
        .filter_map(|(short, _)| {
            hypotheses
                .iter()
                .any(|(full, _)| {
                    short.category == full.category
                        && short.span.start == full.span.start
                        && short.span.end < full.span.end
                        && direct_role(doc, *full)
                            .or_else(|| qualified_local_form(doc, *full))
                            .is_some()
                })
                .then_some(*short)
        })
        .collect();
    let candidates: Vec<_> = hypotheses
        .iter()
        .filter(|(r, _)| !dominated.contains(r))
        .collect();
    let accepted = candidates.iter().copied().filter(|(candidate, _)| {
        !candidates
            .iter()
            .any(|(other, _)| other != candidate && intersects(other.span, candidate.span))
    });
    for (reading, (proof, pair)) in accepted {
        let span = reading.span;
        mentions.push(Mention {
            id: crate::MentionId(0),
            span,
            kind: reading.category.kind(),
            sensitivity: crate::Sensitivity::Unresolved,
            preservation_reason: None,
            documentary_evidence: None,
            protection_reason: None,
            initial_extension: None,
            boundary_competition: None,
            category_reason: None,
            nominative_validation: None,
            composed_value: None,
            proposal: Some(ProposalDecision {
                previous: None,
                documentary_spans: proof.clone(),
                corroboration: *pair,
                reason: ProposalReason::ContextualRecovery,
            }),
            corroborated_raw_indices: raw
                .iter()
                .enumerate()
                .filter(|(_, r)| {
                    r.span == span
                        && r.label.as_deref().and_then(Category::from_label)
                            == Some(reading.category)
                })
                .map(|(i, _)| i)
                .collect(),
            identity: None,
            evidence: Vec::new(),
            categories: vec![reading.category.label().into()],
            native_evidence: Vec::new(),
        });
    }
}
fn documentary_pair(
    doc: &Document,
    index: &EvidenceIndex<'_>,
    reading: Reading,
) -> Option<Corroboration> {
    let target = role_compatible(doc, reading)?;
    index.recovery_proof(doc, reading, target)
}

fn inverted_nominal_argument(doc: &Document, reading: Reading) -> Option<Span> {
    if reading.category != Category::Person {
        return None;
    }
    let surface = doc.slice(reading.span).ok()?;
    let t: Vec<_> = surface.split_whitespace().collect();
    if !matches!(t.as_slice(),[a,b] if a.chars().filter(|c|c.is_alphabetic()).all(char::is_uppercase) &&
        a.contains('-') && name_token(b,false) && b.chars().skip(1).all(char::is_lowercase))
    {
        return None;
    }
    let (_, left, _) = context(doc, reading.span);
    let ended = left.trim_end();
    let preceded = ended.strip_suffix(" à")?;
    let verb = preceded.split_whitespace().next_back()?;
    if !matches!(
        verb.to_lowercase().as_str(),
        "adressé"
            | "adressée"
            | "transmis"
            | "transmise"
            | "remis"
            | "remise"
            | "notifié"
            | "notifiée"
    ) {
        return None;
    }
    role_compatible(doc, reading)
}

fn category_proposals(doc: &Document, index: &EvidenceIndex, incumbent: &Mention) -> Vec<Proposal> {
    if !matches!(incumbent.categories.as_slice(), [c] if matches!(c.as_str(), "person" | "city" | "organization" | "court_name"))
    {
        return Vec::new();
    }
    let choices: Vec<_> = index
        .within(incumbent.span)
        .filter(|r| r.span == incumbent.span)
        .collect();
    let mut endorsed = Vec::new();
    for reading in choices {
        let local = direct_role(doc, reading);
        let mut proof = Vec::new();
        let mut pair = None;
        if let Some(span) = local {
            proof.push(span);
        } else if let Some(witness) = documentary_pair(doc, index, reading) {
            proof.extend([witness.source.kernel, witness.target.kernel]);
            pair = Some(witness);
        } else if let Some(kernel) = inverted_nominal_argument(doc, reading) {
            proof.push(kernel);
        } else {
            continue;
        }
        endorsed.push(Proposal {
            parts: vec![reading],
            proof,
            pair,
            reason: ProposalReason::DocumentedCategory,
        });
    }
    // Keep ambiguity even when one supported category is the incumbent.
    if let [winner] = endorsed.as_slice()
        && incumbent.categories[0] != winner.parts[0].category.label()
    {
        endorsed
    } else {
        Vec::new()
    }
}

fn organization_bounds(
    doc: &Document,
    index: &EvidenceIndex,
    incumbent: &Mention,
) -> Vec<Proposal> {
    let old = incumbent.span;
    let (begin, _, right) = context(doc, old);
    let Some(line) = doc.span(begin, old.end + right.len()).ok() else {
        return Vec::new();
    };
    let mut choices = Vec::new();
    for reading in index.within(line) {
        let span = reading.span;
        if reading.category != Category::Organization
            || span == old
            || !((span.start <= old.start && old.end <= span.end)
                || (old.start <= span.start && span.end <= old.end))
            || !complete(doc, span)
            || index.independent_overlap(span)
        {
            continue;
        }
        let Ok(value) = doc.slice(span) else { continue };
        if !organization_form(value) {
            continue;
        }
        // A reduction must remove only the explicit introducer. Never trim
        // words that may themselves be part of the actual legal name.
        if old.start <= span.start && span.end <= old.end {
            let removed = &doc.text()[old.start..span.start];
            if span.end != old.end
                || !matches!(
                    removed.trim().to_lowercase().as_str(),
                    "avis de"
                        | "rapport de"
                        | "rapport établi par"
                        | "fiche de"
                        | "courrier de"
                        | "note émise par"
                        | "document établi par"
                )
            {
                continue;
            }
        }
        let (proof, pair) = if let Some(local) = direct_role(doc, reading) {
            (vec![local], None)
        } else if let Some(witness) = documentary_pair(doc, index, reading) {
            (
                vec![witness.source.kernel, witness.target.kernel],
                Some(witness),
            )
        } else if let Some(local) = qualified_local_form(doc, reading) {
            (vec![local], None)
        } else {
            continue;
        };
        choices.push(Proposal {
            parts: vec![reading],
            proof,
            pair,
            reason: ProposalReason::DocumentedOrganizationBounds,
        });
    }
    choices
}

fn organizational_designator(value: &str) -> bool {
    legal_form(value)
        || matches!(
            value.split_whitespace().next(),
            Some(
                "Dépôt"
                    | "Administration"
                    | "Agence"
                    | "Atelier"
                    | "Ateliers"
                    | "Bureau"
                    | "Bureaux"
                    | "Centre"
                    | "Collectivité"
                    | "Direction"
                    | "École"
                    | "Institut"
                    | "Laboratoire"
                    | "Maison"
                    | "Office"
                    | "Régie"
                    | "Service"
                    | "Syndicat"
                    | "Université"
            )
        )
}

fn footprint(original: Span, proposal: &Proposal) -> Span {
    proposal.parts.iter().fold(original, |extent, part| Span {
        start: extent.start.min(part.span.start),
        end: extent.end.max(part.span.end),
    })
}

/// An edit is accepted only when there is one distinct reading for the
/// incumbent and its footprint is independent of every other proposed edit.
/// All choices see the same immutable originals.
pub(crate) fn reconcile(doc: &Document, index: &EvidenceIndex, mentions: &mut Vec<Mention>) {
    let mut choices = Vec::new();
    for (i, incumbent) in mentions.iter().enumerate() {
        let span = incumbent.span;
        if index.independent_overlap(span)
            || incumbent.initial_extension.is_some()
            || incumbent.boundary_competition.is_some()
            || incumbent.nominative_validation.is_some()
            || incumbent.category_reason.is_some()
            || incumbent.evidence.is_empty()
            || !matches!(incumbent.categories.as_slice(), [c] if matches!(c.as_str(), "person" | "organization" | "city" | "court_name"))
        {
            continue;
        }
        if mentions
            .iter()
            .enumerate()
            .any(|(j, m)| i != j && intersects(m.span, span))
        {
            continue;
        }
        let mut alternatives =
            if matches!(incumbent.categories[0].as_str(), "person" | "organization") {
                split_proposals(doc, index, span)
            } else {
                Vec::new()
            };
        if alternatives.is_empty() {
            alternatives = category_proposals(doc, index, incumbent);
            let mut bounds = organization_bounds(doc, index, incumbent);
            if let ([exact], [full]) = (alternatives.as_slice(), bounds.as_slice())
                && exact.parts[0].category == full.parts[0].category
                && full.parts[0].span.start <= exact.parts[0].span.start
                && exact.parts[0].span.end <= full.parts[0].span.end
            {
                // Both readings support the same category, and the complete
                // locally corroborated form also covers the exact hypothesis.
                alternatives.clear();
            }
            alternatives.append(&mut bounds);
        }
        if let [only] = alternatives.as_slice() {
            let area = footprint(span, only);
            if !index.independent_overlap(area)
                && !mentions
                    .iter()
                    .enumerate()
                    .any(|(j, m)| i != j && intersects(m.span, area))
            {
                choices.push((i, area, only.clone()));
            }
        }
    }
    let competing: BTreeSet<_> = choices
        .iter()
        .flat_map(|(i, a, _)| {
            choices
                .iter()
                .filter(move |(j, b, _)| i != j && intersects(*a, *b))
                .map(|(j, _, _)| *j)
        })
        .collect();
    for (i, _, choice) in choices
        .into_iter()
        .rev()
        .filter(|(i, _, _)| !competing.contains(i))
    {
        let old = &mentions[i];
        let decision = ProposalDecision {
            previous: Some(old.span),
            documentary_spans: choice.proof,
            corroboration: choice.pair,
            reason: choice.reason,
        };
        let parts: Vec<_> = choice
            .parts
            .into_iter()
            .map(|reading| {
                let mut next = old.clone();
                next.span = reading.span;
                next.kind = reading.category.kind();
                next.categories = vec![reading.category.label().into()];
                next.proposal = Some(decision.clone());
                next
            })
            .collect();
        mentions.splice(i..i + 1, parts);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Sensitivity, analyze_with_signals};

    fn obs<'a>(doc: &'a Document, surface: &str, label: &str, source: Source) -> Observation<'a> {
        let start = doc.text().find(surface).unwrap();
        at(
            doc,
            doc.span(start, start + surface.len()).unwrap(),
            label,
            source,
        )
    }

    fn at<'a>(doc: &'a Document, span: Span, label: &str, source: Source) -> Observation<'a> {
        let kind = Category::from_label(label).map_or(Kind::Other, Category::kind);
        let mut row = doc.observe(span, kind, source, Some(0.05)).unwrap();
        row.label = Some(label.into());
        row
    }

    #[test]
    fn splits_only_a_complete_explainable_transition_not_an_intermediate_identifier() {
        for (middle, expected) in [
            (" ne vaut pas accord. Me ", 2),
            (" réf. 1938. Me ", 1),
            (" et SAS des Ailes. Me ", 1),
            (" (Pièce médicale) . Me ", 1),
        ] {
            let text = format!("Mme Lise Colbert témoigne.\nLise{middle}Rochard annexe la pièce.");
            let doc = Document::new(text);
            let start = doc.text().rfind("Lise").unwrap();
            let end = doc.text().find("Rochard").unwrap() + "Rochard".len();
            let whole = doc.span(start, end).unwrap();
            let original = at(&doc, whole, "full_name", Source::Neural);
            let short = at(
                &doc,
                doc.span(start, start + "Lise".len()).unwrap(),
                "first_name",
                Source::Neural,
            );
            let right = obs(&doc, "Rochard", "last_name", Source::Neural);
            let anchor = obs(&doc, "Lise Colbert", "full_name", Source::Neural);
            let got =
                analyze_with_signals(&doc, &[original], &[], &[short, right, anchor]).unwrap();
            let between = got
                .mentions()
                .iter()
                .filter(|m| intersects(m.span, whole))
                .count();
            assert_eq!(between, expected, "{middle}");
        }
    }
    #[test]
    fn nominative_arbitration_preserves_same_spelling_with_a_different_role() {
        let doc=Document::new("Zoé Ancre-Rivage déclare être témoin.\nUne copie est signée par Zoé.\nLa société Zoé transmet sa facture.".into());
        let target_p = doc.text().match_indices("Zoé").nth(1).unwrap().0;
        let target_o = doc.text().rfind("Zoé").unwrap();
        let span_p = doc.span(target_p, target_p + "Zoé".len()).unwrap();
        let span_o = doc.span(target_o, target_o + "Zoé".len()).unwrap();
        let incumbent = [
            at(&doc, span_p, "city", Source::Neural),
            at(&doc, span_o, "city", Source::Neural),
        ];
        let raw = [
            obs(&doc, "Zoé Ancre-Rivage", "full_name", Source::Neural),
            at(&doc, span_p, "first_name", Source::Neural),
            at(&doc, span_o, "first_name", Source::Neural),
        ];
        let got = analyze_with_signals(&doc, &incumbent, &[], &raw).unwrap();
        let p = got.mentions().iter().find(|m| m.span == span_p).unwrap();
        let o = got.mentions().iter().find(|m| m.span == span_o).unwrap();
        assert_eq!(p.categories, ["person"]);
        assert!(p.proposal.as_ref().unwrap().corroboration.is_some());
        assert_eq!(o.categories, ["city"]);
        assert!(got.mentions().iter().all(|m| m.identity.is_none()));
    }
    #[test]
    fn coordination_requires_an_external_role_and_a_plural_predicate() {
        for (sentence, expected) in [
            ("Éloïse et Centre des Forges ont signé la pièce.", true),
            ("Éloïse et Centre des Forges a signé la pièce.", false),
            (
                "La société Éloïse et Centre des Forges ont signé la pièce.",
                false,
            ),
            ("Éloïse et le dossier ont été déposés.", false),
        ] {
            let doc = Document::new(format!("Mme Éloïse Vernet témoigne.\n{sentence}"));
            let start = doc.text().rfind("Éloïse").unwrap();
            let span = doc.span(start, start + "Éloïse".len()).unwrap();
            let a = obs(&doc, "Éloïse Vernet", "full_name", Source::Neural);
            let b = at(&doc, span, "first_name", Source::Neural);
            let got = analyze_with_signals(&doc, &[], &[], &[a, b]).unwrap();
            let row = got.mentions().iter().find(|m| m.span == span);
            assert_eq!(row.is_some(), expected, "{sentence}");
            if let Some(row) = row {
                assert!(row.proposal.as_ref().unwrap().corroboration.is_some());
            }
        }
        let doc = Document::new("Me Camille Valin transmet la pièce.".into());
        let a = obs(&doc, "Me Camille Valin", "full_name", Source::Neural);
        let b = obs(&doc, "Me", "first_name", Source::Neural);
        assert!(
            analyze_with_signals(&doc, &[], &[], &[a, b])
                .unwrap()
                .mentions()
                .iter()
                .all(|m| m.span != doc.span(0, 2).unwrap())
        );
        let span = doc.span(3, 10).unwrap();
        let other = doc.span(3, 16).unwrap();
        assert!(
            Corroboration::new(
                Attestation {
                    occurrence: other,
                    kernel: doc.span(17, 25).unwrap()
                },
                Attestation {
                    occurrence: span,
                    kernel: doc.span(17, 33).unwrap()
                }
            )
            .is_none()
        );
    }
    #[test]
    fn recovery_requires_local_corroboration_even_when_a_detector_is_confident() {
        let doc = Document::new("Mme Céliane Rivage-Serein témoigne.\nCéliane déclare être partie.\nLa société Céliane signe.\nLe registre contient Boréal.\nAlex Orme-Perron demande la copie.".into());
        let anchor = obs(&doc, "Céliane Rivage-Serein", "full_name", Source::Neural);
        let deceptive = obs(&doc, "Boréal", "first_name", Source::Neural);
        let full = obs(&doc, "Alex Orme-Perron", "full_name", Source::Neural);
        let output = analyze_with_signals(&doc, &[], &[], &[anchor, deceptive, full]).unwrap();
        let rows: Vec<_> = output
            .mentions()
            .iter()
            .map(|m| doc.slice(m.span).unwrap())
            .collect();
        assert_eq!(
            rows,
            ["Céliane Rivage-Serein", "Céliane", "Alex Orme-Perron"]
        );
        assert!(
            output
                .mentions()
                .iter()
                .all(|m| m.identity.is_none() && m.sensitivity == Sensitivity::Unresolved)
        );
        let doc = Document::new("Déposé à Clairbois. Le tableau est clair.".into());
        let a = obs(&doc, "Clairbois", "first_name", Source::Neural);
        let b = obs(&doc, "Clairbois", "full_name", Source::Neural);
        assert!(
            analyze_with_signals(&doc, &[], &[], &[a, b])
                .unwrap()
                .mentions()
                .is_empty()
        );
    }
    #[test]
    fn organization_bounds_need_a_unique_full_local_reading() {
        let doc =
            Document::new("Au dossier : L’avis de Bureau des Nuages cite le règlement.".into());
        let target = obs(&doc, "Nuages", "city", Source::Neural);
        let full = obs(
            &doc,
            "Bureau des Nuages",
            "organization_name",
            Source::Neural,
        );
        let output = analyze_with_signals(&doc, &[target], &[], &[full]).unwrap();
        assert_eq!(
            doc.slice(output.mentions()[0].span).unwrap(),
            "Bureau des Nuages"
        );
        assert_eq!(output.mentions()[0].sensitivity, Sensitivity::Unresolved);
        let doc = Document::new("Société des Nuages Boréaux est distincte de Bureau des Nuages. Les Nuages sont visibles.".into());
        let start = doc.text().rfind("Nuages").unwrap();
        let target = at(
            &doc,
            doc.span(start, start + "Nuages".len()).unwrap(),
            "city",
            Source::Neural,
        );
        let a = obs(
            &doc,
            "Société des Nuages Boréaux",
            "organization_name",
            Source::Neural,
        );
        let b = obs(
            &doc,
            "Bureau des Nuages",
            "organization_name",
            Source::Neural,
        );
        let output = analyze_with_signals(&doc, &[target], &[], &[a, b]).unwrap();
        let row = output
            .mentions()
            .iter()
            .find(|m| m.span.start == start)
            .unwrap();
        assert_eq!(row.categories, ["city"]);
        assert!(row.proposal.is_none());
        let doc = Document::new(
            "Le groupe Nuages, à distinguer de sa filiale Nuages Boréaux, a signé.".into(),
        );
        let target = obs(&doc, "Nuages", "organization_name", Source::Neural);
        let full = obs(&doc, "Nuages Boréaux", "organization_name", Source::Neural);
        let output = analyze_with_signals(&doc, &[target], &[], &[full]).unwrap();
        assert!(
            output
                .mentions()
                .iter()
                .filter(|m| !m.evidence.is_empty())
                .all(|m| m.proposal.is_none())
        );
    }

    #[test]
    fn same_geometry_category_uses_target_context_and_independent_anchor() {
        let surface = "Aurore";
        let document = |part| format!("Mme Aurore Boréal témoigne.\n{part}");
        for (sentence, expected) in [
            ("Aurore soutient avoir vu la pièce.", "person"),
            ("La commune d’Aurore a transmis la délibération.", "city"),
            ("La société Aurore signe une convention.", "city"),
            ("Aurore.", "city"),
        ] {
            let text = document(sentence);
            let doc = Document::new(text);
            let start = doc.text().rfind(surface).unwrap();
            let span = doc.span(start, start + surface.len()).unwrap();
            let original = at(&doc, span, "city", Source::Neural);
            let alternative = at(&doc, span, "first_name", Source::Neural);
            let attestation = obs(&doc, "Aurore Boréal", "full_name", Source::Neural);
            let output =
                analyze_with_signals(&doc, &[original], &[], &[alternative, attestation]).unwrap();
            let row = output.mentions().iter().find(|m| m.span == span).unwrap();
            assert_eq!(row.span, span);
            assert_eq!(row.categories, [expected], "{sentence}");
            assert_eq!(row.sensitivity, Sensitivity::Unresolved);
        }
        let doc = Document::new("Maître Noé Clair répond au courrier.".into());
        let target = obs(&doc, "Noé Clair", "company_name", Source::Neural);
        let right = obs(&doc, "Noé Clair", "full_name", Source::Neural);
        let output = analyze_with_signals(&doc, &[target], &[], &[right]).unwrap();
        assert_eq!(output.mentions()[0].categories, ["person"]);
        assert_eq!(
            output.mentions()[0].proposal.as_ref().unwrap().reason,
            ProposalReason::DocumentedCategory
        );
    }

    #[test]
    fn splits_only_unambiguous_binary_roles_and_keeps_original_provenance() {
        let left = "Zoé Derval";
        let right = "Association des Verres Bleus";
        for (sep, expected) in [
            (", pour ", 2),
            (" et ", 1),
            (" / ", 1),
            (", ID-203991, ", 1),
        ] {
            let combined = format!("{left}{sep}{right}");
            let doc = Document::new(format!("{combined}, confirme la réception."));
            let incumbent = obs(&doc, &combined, "person_name", Source::Neural);
            let first = obs(&doc, left, "full_name", Source::Neural);
            let second = obs(&doc, right, "organization_name", Source::Neural);
            let result = analyze_with_signals(&doc, &[incumbent], &[], &[first, second]).unwrap();
            assert_eq!(result.mentions().len(), expected, "{sep}");
            if expected == 2 {
                for part in result.mentions() {
                    let decision = part.proposal.as_ref().unwrap();
                    assert_eq!(doc.slice(decision.previous.unwrap()).unwrap(), combined);
                    assert_eq!(part.evidence, [0]);
                    assert_eq!(part.sensitivity, Sensitivity::Unresolved);
                    assert!(!decision.documentary_spans.is_empty());
                }
            }
        }
        let doc = Document::new(
            "Zoé Derval, pour Association des Verres Bleus, confirme la réception.".into(),
        );
        let incumbent = obs(
            &doc,
            "Zoé Derval, pour Association des Verres Bleus",
            "person_name",
            Source::Neural,
        );
        let rule = obs(&doc, "pour", "account_id", Source::Rule);
        let first = obs(&doc, "Zoé Derval", "full_name", Source::Neural);
        let second = obs(
            &doc,
            "Association des Verres Bleus",
            "organization_name",
            Source::Neural,
        );
        assert!(
            analyze_with_signals(&doc, &[incumbent, rule], &[], &[first, second])
                .unwrap()
                .mentions()
                .iter()
                .all(|m| m.proposal.is_none())
        );
    }

    #[test]
    fn company_name_with_and_or_a_person_component_does_not_split_on_shape_alone() {
        let doc = Document::new("Michel Brume et Fils Transports a comparu.".into());
        let all = "Michel Brume et Fils Transports";
        let incumbent = obs(&doc, all, "organization_name", Source::Neural);
        let first = obs(&doc, "Michel Brume", "full_name", Source::Neural);
        let second = obs(&doc, "Fils Transports", "organization_name", Source::Neural);
        let result = analyze_with_signals(&doc, &[incumbent], &[], &[first, second]).unwrap();
        assert_eq!(doc.slice(result.mentions()[0].span).unwrap(), all);
        assert_eq!(result.mentions().len(), 1);
    }
}
