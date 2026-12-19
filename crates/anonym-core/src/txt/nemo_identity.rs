//! Assign only admitted S2 full names with independent civil-title evidence.
//! Unresolved observations retain their original protection and review span.
use super::{
    ByteSpan, Category, Detection, DetectionReport, DetectionSource, NemoDisposition,
    detection::{Form, Identity},
    identity::{
        AliasLists, person_name, person_owners, person_spelling, remove_accents, surname_particle,
    },
    protected::ProtectedRanges,
    pseudonyms::{Dictionary, GivenNameGender, explicit_person_gender, generator_accepts},
    surface::{canonical, name_hyphen, restoration_boundary},
};
use regex::Regex;
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::{Arc, LazyLock},
};
use unicode_normalization_alignments::char::is_combining_mark;

struct Name {
    original: ByteSpan,
    detection: Detection,
    title_start: usize,
    title: Option<GivenNameGender>,
    eligible: bool,
    #[cfg(feature = "identity-diagnostics")]
    failures: Vec<&'static str>,
}

fn name(text: &str, item: &Detection) -> Option<Name> {
    static PREFIX: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)^(?:m\.|monsieur|mme\.?|madame|mlle\.?|mademoiselle)\p{Zs}+").unwrap()
    });
    let original = item.span;
    let raw = original.slice(text).ok()?;
    let mut detection = item.clone();
    if let Some(prefix) = PREFIX.find(raw) {
        detection.span.start += prefix.end();
    }
    let surface = detection.span.slice(text).ok()?;
    let parts = person_name(surface)?;
    let before = &text[..detection.span.start];
    let trimmed = before.trim_end_matches(|c: char| c.is_whitespace() && !c.is_control());
    let token = trimmed
        .rsplit(|c: char| !c.is_alphabetic() && c != '.')
        .next()?;
    let title = (trimmed.len() < before.len())
        .then(|| explicit_person_gender(text, detection.span.start, surface))
        .flatten();
    let title_start = title.map_or(detection.span.start, |_| trimmed.len() - token.len());
    // Restrict automatic anchors to a given name and a complete surname.
    // Initials, prose, middle names and vertically separated tokens are not anchors.
    let eligible = parts.middle.is_empty()
        && surface.split(' ').all(|word| {
            surname_particle(word)
                || (word.starts_with(char::is_uppercase)
                    && word.chars().filter(|c| c.is_alphabetic()).count() >= 2
                    && word.chars().all(|c| {
                        c.is_alphabetic()
                            || is_combining_mark(c)
                            || name_hyphen(c)
                            || matches!(c, '\'' | '’')
                    }))
        })
        && restoration_boundary(text, detection.span.start, detection.span.end)
        && generator_accepts(Category::Person, surface);
    Some(Name {
        original,
        detection,
        title_start,
        title,
        eligible,
        #[cfg(feature = "identity-diagnostics")]
        failures: if eligible { Vec::new() } else { vec!["invalid_full_name_spelling_or_bounds"] },
    })
}

fn adjacent_distinct(text: &str, left: &Name, right: &Name) -> bool {
    text.get(left.original.end..right.title_start)
        .is_some_and(|gap| {
            matches!(
                canonical(gap.trim()).as_str(),
                "et" | "ou" | "&" | "," | ";"
            )
        })
}

pub(super) fn assign_established_people(
    text: &str,
    protected: &ProtectedRanges,
    history: Option<&Dictionary>,
    report: &mut DetectionReport,
) {
    #[cfg(feature = "identity-diagnostics")]
    let trial = super::identity_diagnostics::s2_title_refinement_trial_enabled();
    #[cfg(not(feature = "identity-diagnostics"))]
    let trial = false;
    assign_people(text, protected, history, report, trial);
}

/// R2 research witness only; the product entry point never enables it.
#[cfg(test)]
pub(super) fn trial_title_refinement(
    text: &str,
    protected: &ProtectedRanges,
    history: Option<&Dictionary>,
    report: &mut DetectionReport,
) {
    assign_people(text, protected, history, report, true);
}

fn assign_people(
    text: &str,
    protected: &ProtectedRanges,
    history: Option<&Dictionary>,
    report: &mut DetectionReport,
    trial_title_refinement: bool,
) {
    let rows: BTreeSet<_> = report
        .nemo_product_observations
        .iter()
        .filter(|row| {
            row.raw.label == "person_name"
                && row.mapped_category == Some(Category::Person)
                && row.disposition == NemoDisposition::ReviewRequired
        })
        .map(|row| ByteSpan {
            start: row.raw.start,
            end: row.raw.end,
        })
        .collect();
    let mut refinements = BTreeMap::<ByteSpan, usize>::new();
    if trial_title_refinement {
        for row in report.nemo_product_observations.iter().filter(|row| {
            row.disposition == NemoDisposition::CivilTitleReview
                && row.raw.source == "fallback"
                && row.raw.label == "person_name"
                && row.mapped_category == Some(Category::Person)
        }) {
            let raw = ByteSpan { start: row.raw.start, end: row.raw.end };
            if let Some(span) = super::nemo_adapter::titled_fallback_name(text, raw, protected) {
                *refinements.entry(span).or_default() += 1;
            }
        }
    }
    #[cfg(feature = "identity-diagnostics")]
    let any_raw_person: BTreeSet<_> = report.nemo_product_observations.iter()
        .filter(|row| row.raw.label == "person_name" && row.mapped_category == Some(Category::Person))
        .map(|row| ByteSpan { start: row.raw.start, end: row.raw.end })
        .collect();
    let mut upper_end = 0;
    let mut isolated = BTreeSet::new();
    // The adapter leaves these sorted. A span involved in another pending
    // decision cannot be promoted on the strength of its name alone.
    for (index, item) in report.identifier_reviews.iter().enumerate() {
        let next = report.identifier_reviews.get(index + 1);
        if upper_end <= item.span.start && next.is_none_or(|next| item.span.end <= next.span.start)
        {
            isolated.insert(item.span);
        }
        upper_end = upper_end.max(item.span.end);
    }
    let mut groups = BTreeMap::<_, Vec<Name>>::new();
    for item in report
        .identifier_reviews
        .iter()
        .chain(&report.entities)
        .filter(|item| item.category == Category::Person)
    {
        let Some(mut name) = name(text, item) else {
            #[cfg(feature = "identity-diagnostics")]
            if !trial_title_refinement {
                super::identity_diagnostics::observe_s2_identity_gates(&["not_parsed_as_full_name"]);
            }
            continue;
        };
        #[cfg(feature = "identity-diagnostics")]
        {
            if item.source != DetectionSource::Nemo { name.failures.push("not_nemo_source"); }
            if !any_raw_person.contains(&item.span) { name.failures.push("no_exact_native_person_range"); }
            if any_raw_person.contains(&item.span) && !rows.contains(&item.span) {
                name.failures.push("exact_range_not_review_required");
            }
            if !isolated.contains(&item.span) { name.failures.push("not_isolated_pending_range"); }
            if protected.overlaps(item.span) { name.failures.push("protected_overlap"); }
        }
        name.eligible &= item.source == DetectionSource::Nemo
            && (rows.contains(&item.span)
                || (name.title.is_some() && refinements.get(&item.span) == Some(&1)))
            && isolated.contains(&item.span)
            && !protected.overlaps(item.span);
        let surface = &text[name.detection.span.start..name.detection.span.end];
        groups
            .entry(remove_accents(&person_spelling(surface)))
            .or_default()
            .push(name);
    }
    let mut assigned = BTreeMap::new();
    let lists = std::cell::OnceCell::new();
    let mut saved = BTreeMap::<_, BTreeSet<_>>::new();
    if let Some(history) = history {
        for (_, surface, owner, _) in
            history
                .identity_surfaces()
                .filter(|(category, _, _, form)| {
                    *category == Category::Person && *form == Some(Form::Full)
                })
        {
            saved.entry(canonical(surface)).or_default().insert(owner);
        }
    }
    for (spelling, mut group) in groups {
        group.sort_by_key(|name| name.original);
        let titles: BTreeSet<_> = group.iter().filter_map(|name| name.title).collect();
        // This trial resolves a boundary, not a homonym. Never enlarge an
        // existing multi-mention cohort using the newly available evidence.
        if trial_title_refinement
            && group.len() > 1
            && group.iter().any(|name| {
                !rows.contains(&name.original) && refinements.contains_key(&name.original)
            })
        {
            continue;
        }
        #[cfg(feature = "identity-diagnostics")]
        if !trial_title_refinement {
            let ineligible = group.iter().any(|name| !name.eligible);
            let adjacent = group.windows(2).any(|pair| adjacent_distinct(text, &pair[0], &pair[1]));
            for member in &group {
                let mut failures = member.failures.clone();
                if titles.is_empty() { failures.push("group_no_civil_title"); }
                if titles.len() > 1 { failures.push("group_conflicting_civil_titles"); }
                if ineligible { failures.push("group_has_ineligible_member"); }
                if adjacent { failures.push("group_explicit_distinct_coordination"); }
                super::identity_diagnostics::observe_s2_identity_gates(&failures);
            }
        }
        if titles.len() != 1
            || group.iter().any(|name| !name.eligible)
            || group
                .windows(2)
                .any(|pair| adjacent_distinct(text, &pair[0], &pair[1]))
        {
            continue;
        }
        let surfaces: Vec<_> = group
            .iter()
            .map(|name| &text[name.detection.span.start..name.detection.span.end])
            .collect();
        let first = canonical(surfaces[0]);
        let mut owner = if surfaces.iter().all(|surface| canonical(surface) == first) {
            first
        } else {
            // Reuse the historical spelling evidence (including its confidence
            // requirement and competing-spelling checks), without propagating
            // new detections or inventing short-name aliases.
            let seeds: Vec<_> = group.iter().map(|name| name.detection.clone()).collect();
            let owners = person_owners(text, &seeds, lists.get_or_init(|| AliasLists::find(text)));
            let Some(owner) = owners.get(&first) else {
                continue;
            };
            if surfaces
                .iter()
                .any(|surface| owners.get(&canonical(surface)) != Some(owner))
            {
                continue;
            }
            owner.clone()
        };
        let known: BTreeSet<_> = surfaces
            .iter()
            .filter_map(|surface| saved.get(&canonical(surface)))
            .flat_map(|owners| owners.iter().copied())
            .collect();
        if !known.is_empty() {
            let Some(&known_owner) = known.first().filter(|_| known.len() == 1) else {
                continue;
            };
            if remove_accents(&person_spelling(known_owner)) != spelling {
                continue;
            }
            owner = known_owner.to_owned();
        }
        let identity = Identity {
            canonical: owner,
            form: Form::Full,
        };
        if history.is_some_and(|history| {
            surfaces
                .iter()
                .any(|surface| history.identity_conflict(Category::Person, surface, &identity))
        }) {
            continue;
        }
        for mut name in group {
            name.detection.identity = Some(identity.clone());
            assigned.insert(name.original, name.detection);
        }
    }
    if assigned.is_empty() {
        return;
    }
    for row in Arc::make_mut(&mut report.nemo_product_observations) {
        let span = ByteSpan {
            start: row.raw.start,
            end: row.raw.end,
        };
        if row.disposition == NemoDisposition::ReviewRequired && assigned.contains_key(&span) {
            row.disposition = NemoDisposition::Accepted;
        }
    }
    report.identifier_reviews.retain(|item| {
        if item.category == Category::Person
            && let Some(detection) = assigned.remove(&item.span)
        {
            report.entities.push(detection);
            return false;
        }
        true
    });
    report.entities.sort_by_key(Detection::span);
}
