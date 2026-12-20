//! Assign admitted S2 names using civil-title and name-component evidence.
//! The existing external-title anchor can corroborate an equivalent row
//! whose native span included its title; the title itself stays visible.
//! Unresolved observations retain their original protection and review span.
use super::{
    ByteSpan, Category, Detection, DetectionReport, DetectionSource, NemoDisposition,
    detection::{Form, Identity},
    identity::{
        AliasLists, name_component, person_name, person_owners, person_spelling, remove_accents,
        surname_particle,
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
    outside_anchor: bool,
}

fn name(text: &str, item: &Detection) -> Option<Name> {
    static PREFIX: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)^(?:m\.|mr\.?|monsieur|mme\.?|madame|mlle\.?|mademoiselle)\p{Zs}+")
            .unwrap()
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
        outside_anchor: false,
    })
}

fn distinct_separator(gap: &str) -> bool {
    matches!(
        canonical(gap.trim()).as_str(),
        "et" | "ou" | "&" | "," | ";"
    )
}

fn adjacent_distinct(text: &str, left: &Name, right: &Name) -> bool {
    text.get(left.original.end..right.title_start)
        .is_some_and(distinct_separator)
}

fn short_or_full_title(text: &str, span: ByteSpan) -> (Option<GivenNameGender>, usize) {
    let title = explicit_person_gender(text, span.start, &text[span.start..span.end]);
    let before =
        text[..span.start].trim_end_matches(|c: char| c.is_whitespace() && !c.is_control());
    let prefix = before
        .rsplit(|c: char| !c.is_alphabetic() && c != '.')
        .next()
        .unwrap_or("");
    (
        title,
        if title.is_some() {
            before.len() - prefix.len()
        } else {
            span.start
        },
    )
}

pub(super) fn assign_established_people(
    text: &str,
    protected: &ProtectedRanges,
    history: Option<&Dictionary>,
    report: &mut DetectionReport,
) {
    let rows: BTreeMap<_, _> = report
        .nemo_product_observations
        .iter()
        .filter(|row| {
            matches!(
                row.raw.label.as_str(),
                "person_name" | "last_name" | "first_name"
            ) && row.mapped_category == Some(Category::Person)
        })
        .filter_map(|row| {
            let raw = ByteSpan {
                start: row.raw.start,
                end: row.raw.end,
            };
            match row.disposition {
                NemoDisposition::ReviewRequired => Some((raw, (true, raw, row.raw.label.as_str()))),
                NemoDisposition::CivilTitleReview => {
                    let prefix = super::identity::person_title_end(raw.slice(text).ok()?)?;
                    let exact_name = ByteSpan {
                        start: raw.start + prefix,
                        end: raw.end,
                    };
                    Some((exact_name, (false, raw, row.raw.label.as_str())))
                }
                _ => None,
            }
        })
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
            continue;
        };
        name.eligible &= item.source == DetectionSource::Nemo
            && rows
                .get(&item.span)
                .is_some_and(|(_, _, label)| *label == "person_name")
            && isolated.contains(&item.span)
            && !report.homonym_reviews.contains(&item.span)
            && !protected.overlaps(item.span);
        name.outside_anchor = name.title.is_some()
            && rows
                .get(&item.span)
                .is_some_and(|(ordinary, _, _)| *ordinary);
        let surface = &text[name.detection.span.start..name.detection.span.end];
        groups
            .entry(remove_accents(&person_spelling(surface)))
            .or_default()
            .push(name);
    }
    let mut assigned = BTreeMap::new();
    let mut established = BTreeMap::new();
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
        if titles.len() != 1
            // A title stripped by the adapter never establishes a group
            // by itself. Require the existing ordinary, explicit anchor.
            || !group.iter().any(|name| name.eligible && name.outside_anchor)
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
        established.insert(
            identity.canonical.clone(),
            (
                *titles.first().unwrap(),
                group
                    .iter()
                    .map(|name| (name.title_start, name.original.end))
                    .collect::<Vec<_>>(),
            ),
        );
        for mut name in group {
            name.detection.identity = Some(identity.clone());
            assigned.insert(name.original, name.detection);
        }
    }
    if assigned.is_empty() {
        return;
    }
    // Build the component index from *all* complete names, including those
    // left in review: an unresolved competitor must not disappear merely
    // because it could not be assigned. Historical owners only veto; the
    // positive anchor always comes from this document.
    #[derive(Default)]
    struct Components {
        owners: BTreeMap<(Form, String), BTreeSet<Option<String>>>,
        other_roles: BTreeSet<(Form, String)>,
    }
    impl Components {
        fn note_role(&mut self, form: Form, surface: &str) {
            self.other_roles.insert((form, canonical(surface)));
        }

        fn name(&mut self, surface: &str, owner: Option<&str>) {
            if let Some(parts) = person_name(surface) {
                for (form, component) in
                    [(Form::Given, parts.given), (Form::Surname, parts.surname)]
                {
                    self.owners
                        .entry((form, canonical(component)))
                        .or_default()
                        .insert(owner.map(str::to_owned));
                }
                for middle in parts.middle.split_whitespace() {
                    self.note_role(Form::Given, middle);
                    self.note_role(Form::Surname, middle);
                }
            }
        }

        fn unique_owner(&self, form: Form, spelling: &str) -> Option<&str> {
            let (own, opposite) = match form {
                Form::Given => (Form::Given, Form::Surname),
                Form::Surname => (Form::Surname, Form::Given),
                _ => return None,
            };
            let own = (own, spelling.to_owned());
            let opposite = (opposite, spelling.to_owned());
            if self.other_roles.contains(&opposite) || self.owners.contains_key(&opposite) {
                return None;
            }
            self.owners
                .get(&own)
                .filter(|owners| owners.len() == 1)?
                .first()?
                .as_deref()
        }
    }

    let mut components = Components::default();
    for item in report
        .identifier_reviews
        .iter()
        .chain(&report.entities)
        .filter(|item| item.category == Category::Person)
    {
        if let Some(name) = name(text, item) {
            components.name(
                name.detection.span.slice(text).expect("validated name"),
                assigned
                    .get(&item.span)
                    .and_then(|item| item.identity.as_ref())
                    .map(|identity| identity.canonical.as_str()),
            );
        }
    }
    if let Some(history) = history {
        for surface in history.separated_person_surfaces() {
            components.name(surface, None);
        }
        for (_, surface, owner, form) in history
            .identity_surfaces()
            .filter(|(category, _, _, _)| *category == Category::Person)
        {
            match form {
                Some(Form::Full) => components.name(surface, Some(owner)),
                Some(form @ (Form::Given | Form::Surname)) => components.note_role(form, surface),
                _ => {}
            }
        }
    }
    for row in report.nemo_product_observations.iter() {
        let form = match row.raw.label.as_str() {
            "first_name" => Form::Given,
            "last_name" => Form::Surname,
            _ => continue,
        };
        if let Some(surface) = text.get(row.raw.start..row.raw.end) {
            components.note_role(form, surface);
        }
    }

    let mut short = BTreeMap::<_, Vec<_>>::new();
    for item in report
        .identifier_reviews
        .iter()
        .filter(|item| item.category == Category::Person && !assigned.contains_key(&item.span))
    {
        let surface = item.span.slice(text).expect("validated review span");
        if name_component(surface) {
            short
                .entry(canonical(surface))
                .or_default()
                .push((item, surface));
        }
    }
    for (spelling, members) in short {
        // A bare given name needs the explicit typed role on every occurrence.
        // Never infer that role from a civil title or a generic person label.
        let form = if members.iter().all(|(item, _)| {
            rows.get(&item.span)
                .is_some_and(|(_, _, label)| *label == "first_name")
        }) {
            Form::Given
        } else {
            Form::Surname
        };
        let Some(owner) = components.unique_owner(form, &spelling) else {
            continue;
        };
        let Some((gender, full_spans)) = established.get(owner) else {
            continue;
        };
        let identity = Identity {
            canonical: owner.to_owned(),
            form,
        };
        let exact_surface = members[0].1;
        if members.iter().any(|(item, surface)| {
            let title = explicit_person_gender(text, item.span.start, surface);
            // Do not infer a role from a bare person_name label alone.
            !rows
                .get(&item.span)
                .is_some_and(|(_, _, label)| match form {
                    Form::Given => *label == "first_name" && title.is_none(),
                    Form::Surname => {
                        *label == "last_name" || (*label == "person_name" && title == Some(*gender))
                    }
                    _ => false,
                })
                || title.is_some_and(|title| title != *gender)
                || *surface != exact_surface
                || !surface.starts_with(char::is_uppercase)
                || surface.chars().filter(|c| c.is_alphabetic()).count() < 2
                || item.source != DetectionSource::Nemo
                || !isolated.contains(&item.span)
                || report.homonym_reviews.contains(&item.span)
                || protected.overlaps(item.span)
                || !restoration_boundary(text, item.span.start, item.span.end)
                || history.is_some_and(|history| {
                    history.identity_conflict(Category::Person, surface, &identity)
                })
        }) {
            continue;
        }
        let mut spans = full_spans.clone();
        spans.extend(
            members
                .iter()
                .map(|(item, _)| (short_or_full_title(text, item.span).1, item.span.end)),
        );
        spans.sort_unstable();
        if spans.windows(2).any(|pair| {
            text.get(pair[0].1..pair[1].0)
                .is_some_and(distinct_separator)
        }) {
            continue;
        }
        for (item, _) in members {
            let mut item = item.clone();
            item.identity = Some(identity.clone());
            assigned.insert(item.span, item);
        }
    }

    let promoted_raw: BTreeSet<_> = assigned
        .keys()
        .filter_map(|span| rows.get(span).map(|(_, raw, _)| *raw))
        .collect();
    for row in Arc::make_mut(&mut report.nemo_product_observations) {
        let span = ByteSpan {
            start: row.raw.start,
            end: row.raw.end,
        };
        if matches!(
            row.disposition,
            NemoDisposition::ReviewRequired | NemoDisposition::CivilTitleReview
        ) && promoted_raw.contains(&span)
        {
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
