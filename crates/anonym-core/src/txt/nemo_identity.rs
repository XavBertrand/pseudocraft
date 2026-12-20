//! Assign admitted S2 names using civil-title and name-component evidence.
//! A documentary owner has both positive anchors and a separate contradiction
//! check. Geometry and role eligibility are then evaluated per occurrence.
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
    if surface.trim() != surface {
        return None;
    }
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
        && bounded_surname(parts.surname)
        && surface
            .chars()
            .all(|ch| !ch.is_whitespace() || horizontal(ch))
        && surface.split_whitespace().all(|word| {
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

fn horizontal(ch: char) -> bool {
    matches!(ch, ' ' | '\u{a0}' | '\u{202f}')
}

pub(super) fn documentary_distinctness_gap(gap: &str) -> bool {
    matches!(
        canonical(gap.trim()).as_str(),
        "et" | "ou"
            | "&"
            | ","
            | ";"
            | ", distinct de"
            | ", distincte de"
            | "n'est pas la même personne que"
            | "n'était pas la même personne que"
    )
}

fn bounded_surname(surface: &str) -> bool {
    let parts: Vec<_> = surface.split_whitespace().collect();
    (1..=5).contains(&parts.len())
        && surface.trim() == surface
        && surface
            .chars()
            .all(|ch| !ch.is_whitespace() || horizontal(ch))
        && parts.iter().all(|part| {
            name_component(part)
                && (surname_particle(part)
                    || (part.starts_with(char::is_uppercase)
                        && part.chars().filter(|ch| ch.is_alphabetic()).count() >= 2))
        })
        && parts.last().is_some_and(|part| {
            let head = part.starts_with(char::is_uppercase) && !surname_particle(part);
            let attached_particle = part.split_once(['\'', '’']).is_some_and(|(first, tail)| {
                first.eq_ignore_ascii_case("d")
                    && tail.starts_with(char::is_uppercase)
                    && tail.chars().filter(|ch| ch.is_alphabetic()).count() >= 2
            });
            head || attached_particle
        })
}

fn structured_full_name_field(text: &str, title_start: usize) -> bool {
    let line = text[..title_start]
        .rsplit(['\r', '\n'])
        .next()
        .unwrap_or("");
    let Some(field) = line.trim_end_matches(horizontal).strip_suffix(':') else {
        return false;
    };
    matches!(
        canonical(field.trim_matches(horizontal)).as_str(),
        "nom complet" | "identité complète" | "prénom et nom"
    )
}

fn component_key(surface: &str) -> String {
    canonical(surface)
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

fn adjacent_distinct(text: &str, left: &Name, right: &Name) -> bool {
    text.get(left.original.end..right.title_start)
        .is_some_and(documentary_distinctness_gap)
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
            || group
                .iter()
                .any(|name| report.homonym_reviews.contains(&name.original))
            || group
                .windows(2)
                .any(|pair| adjacent_distinct(text, &pair[0], &pair[1]))
        {
            continue;
        }
        let surface = |name: &Name| &text[name.detection.span.start..name.detection.span.end];
        let all_surfaces: Vec<_> = group.iter().map(surface).collect();
        let eligible: Vec<_> = group.iter().filter(|name| name.eligible).collect();
        let Some(first_eligible) = eligible.first() else {
            continue;
        };
        let first = canonical(surface(first_eligible));
        // A trimmed title does not establish an owner by repetition alone.
        // Require independent document structure plus another exact, compatible
        // full-name occurrence in a separate clause. Until then the review can
        // offer a candidate group, but not apply any automatic substitution.
        let corroborated_trimmed = eligible.windows(2).any(|pair| {
            let [earlier, name] = pair else {
                unreachable!()
            };
            name.title.is_some()
                && earlier.title == name.title
                && canonical(surface(name)) == first
                && canonical(surface(earlier)) == first
                && (structured_full_name_field(text, name.title_start)
                    || structured_full_name_field(text, earlier.title_start))
                && text
                    .get(earlier.original.end..name.title_start)
                    .is_some_and(|gap| gap.contains(['.', '\r', '\n']))
        });
        if !eligible.iter().any(|name| name.outside_anchor) && !corroborated_trimmed {
            continue;
        }
        let surfaces: Vec<_> = eligible.iter().map(|name| surface(name)).collect();
        let mut owner = if surfaces.iter().all(|surface| canonical(surface) == first) {
            first
        } else {
            // Reuse the historical spelling evidence (including its confidence
            // requirement and competing-spelling checks), without propagating
            // new detections or inventing short-name aliases.
            let seeds: Vec<_> = eligible.iter().map(|name| name.detection.clone()).collect();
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
        let known: BTreeSet<_> = all_surfaces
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
        if group.iter().any(|name| {
            name.detection.identity.as_ref().is_some_and(|known| {
                known.canonical != identity.canonical || known.form != Form::Full
            })
        }) || history.is_some_and(|history| {
            all_surfaces
                .iter()
                .any(|surface| history.identity_conflict(Category::Person, surface, &identity))
        }) {
            continue;
        }
        established.insert(
            identity.canonical.clone(),
            (
                *titles.first().unwrap(),
                eligible
                    .iter()
                    .map(|name| (name.title_start, name.original.end))
                    .collect::<Vec<_>>(),
            ),
        );
        for name in eligible {
            let mut detection = name.detection.clone();
            detection.identity = Some(identity.clone());
            assigned.insert(name.original, detection);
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
            self.other_roles.insert((form, component_key(surface)));
        }

        fn name(&mut self, surface: &str, owner: Option<&str>) {
            if let Some(parts) = person_name(surface) {
                for (form, component) in
                    [(Form::Given, parts.given), (Form::Surname, parts.surname)]
                {
                    self.owners
                        .entry((form, component_key(component)))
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
    for (span, (_, _, label)) in &rows {
        let form = match *label {
            "first_name" => Form::Given,
            "last_name" => Form::Surname,
            _ => continue,
        };
        if let Ok(surface) = span.slice(text) {
            components.note_role(form, surface);
        }
    }
    // Only product observations can corroborate or veto a component role.
    // The optional native/diagnostic traces may be capped or omitted and
    // must not change a functional decision.

    let mut short = BTreeMap::<_, Vec<_>>::new();
    for item in report
        .identifier_reviews
        .iter()
        .filter(|item| item.category == Category::Person && !assigned.contains_key(&item.span))
    {
        let surface = item.span.slice(text).expect("validated review span");
        let Some((_, _, label)) = rows.get(&item.span) else {
            continue;
        };
        let (title, title_start) = short_or_full_title(text, item.span);
        let form = match *label {
            "first_name" if name_component(surface) => Form::Given,
            "last_name" if bounded_surname(surface) => Form::Surname,
            "person_name" if title.is_some() && bounded_surname(surface) => Form::Surname,
            _ => continue,
        };
        short
            .entry((form, component_key(surface)))
            .or_default()
            .push((item, surface, title, title_start));
    }
    for ((form, spelling), members) in short {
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
        let contradictory_title = members
            .iter()
            .any(|(_, _, title, _)| title.is_some_and(|title| title != *gender));
        // A coordination / explicit denial provides evidence of another
        // possible holder; do not generalize a one-word alias anywhere.
        let mut spans = full_spans.clone();
        spans.extend(
            members
                .iter()
                .map(|(item, _, _, start)| (*start, item.span.end)),
        );
        spans.sort_unstable();
        if spans.windows(2).any(|pair| {
            text.get(pair[0].1..pair[1].0)
                .is_some_and(documentary_distinctness_gap)
        }) {
            continue;
        }
        // Do not make several exact spellings compete for the same reversible
        // short pseudonym. A locally unqualified row is not a veto for exact
        // matching peers; materially different renderings stay in review.
        let mut exact = BTreeMap::<&str, Vec<&Detection>>::new();
        for (item, surface, title, _) in members {
            if (form == Form::Given && title.is_some())
                || title.is_some_and(|title| title != *gender)
                || (contradictory_title && title.is_none())
                || (form == Form::Given && !surface.starts_with(char::is_uppercase))
                || surface.chars().filter(|ch| ch.is_alphabetic()).count() < 2
                || item.source != DetectionSource::Nemo
                || !isolated.contains(&item.span)
                || report.homonym_reviews.contains(&item.span)
                || protected.overlaps(item.span)
                || !restoration_boundary(text, item.span.start, item.span.end)
                || history.is_some_and(|history| {
                    history.identity_conflict(Category::Person, surface, &identity)
                })
            {
                continue;
            }
            exact.entry(surface).or_default().push(item);
        }
        let Some((_, eligible)) = exact
            .into_iter()
            .max_by(|a, b| a.1.len().cmp(&b.1.len()).then_with(|| b.0.cmp(a.0)))
        else {
            continue;
        };
        for item in eligible {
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

#[cfg(test)]
mod tests {
    use crate::{
        inference::{
            EntitySpan, InferenceEngine, InferenceError, InferenceInput, NemoEntity, NemoOutput,
            NemoProfile,
        },
        txt::{Category, DetectionReport, ReviewDecision, TxtSession},
    };

    #[derive(Default)]
    struct Fixture {
        text: String,
        rows: Vec<NemoEntity>,
    }

    impl Fixture {
        fn push(&mut self, before: &str, surface: &str, after: &str, label: &str) {
            self.text.push_str(before);
            let start = self.text.len();
            self.text.push_str(surface);
            self.rows.push(NemoEntity {
                start,
                end: self.text.len(),
                label: label.to_owned(),
                source: "fallback".to_owned(),
                score: Some(0.97),
            });
            self.text.push_str(after);
        }

        fn inspect(&mut self) -> (TxtSession, DetectionReport) {
            let session = TxtSession::with_seed([42; 32]);
            let report = session
                .detect(
                    self.text.as_bytes(),
                    &mut Replay(Some(NemoOutput {
                        profile: NemoProfile::ExperimentalS2,
                        llm_enabled: false,
                        entities: std::mem::take(&mut self.rows),
                        evidence: Default::default(),
                    })),
                )
                .unwrap();
            (session, report)
        }
    }

    struct Replay(Option<NemoOutput>);
    impl InferenceEngine for Replay {
        fn infer(&mut self, _: InferenceInput<'_>) -> Result<Vec<EntitySpan>, InferenceError> {
            panic!("model-free resolver witness should use only exact injected spans")
        }
        fn final_nemo_entities(&mut self, _: &str) -> Result<Option<NemoOutput>, InferenceError> {
            Ok(self.0.take())
        }
    }

    fn assert_round_trip(fixture: &Fixture, session: &mut TxtSession, mut report: DetectionReport) {
        let bytes = fixture.text.as_bytes();
        let plan = session.prepare_review(bytes, &mut report).unwrap();
        let original = report.clone();
        let decisions = vec![ReviewDecision::Automatic; plan.pending.len()];
        report
            .resolve_export_review(bytes, &plan, &decisions, &original)
            .unwrap();
        let result = session.rewrite(bytes, report).unwrap();
        let output = std::str::from_utf8(&result.bytes).unwrap();
        assert_eq!(result.restore(output).plain_text.as_bytes(), bytes);
    }

    fn count_automatic(report: &DetectionReport) -> usize {
        report
            .entities
            .iter()
            .filter(|item| item.category() == Category::Person)
            .count()
    }

    #[test]
    fn one_locally_unqualified_occurrence_does_not_veto_one_hundred_anchored_full_names() {
        let mut fixture = Fixture::default();
        for index in 0..100 {
            if index == 52 {
                // Incompatible local geometry/role: a full-name surface was
                // observed as one first_name, not established as a full name.
                fixture.push(
                    "",
                    "Éloane Terval",
                    " présente un mémoire.\r\n",
                    "first_name",
                );
            }
            fixture.push(
                if index % 2 == 0 {
                    "Mme\u{a0}"
                } else {
                    "Madame "
                },
                "Éloane Terval",
                " répond.\r\n",
                "person_name",
            );
        }
        let (mut session, report) = fixture.inspect();
        assert_eq!(count_automatic(&report), 100);
        assert_eq!(report.identifier_reviews().len(), 1);
        assert_round_trip(&fixture, &mut session, report);
    }

    #[test]
    fn one_conflicting_full_title_vetoes_the_entire_anchor_not_only_that_row() {
        let mut fixture = Fixture::default();
        for index in 0..101 {
            fixture.push(
                if index == 52 { "M. " } else { "Mme " },
                "Claude Terval",
                " répond.\n",
                "person_name",
            );
        }
        let (_, report) = fixture.inspect();
        assert_eq!(count_automatic(&report), 0);
        assert_eq!(report.identifier_reviews().len(), 101);
    }

    #[test]
    fn exact_repeated_full_name_can_anchor_across_two_preserved_civil_title_forms() {
        let mut fixture = Fixture::default();
        fixture.push("Nom complet : ", "Mme Éloane Terval", "\r\n", "person_name");
        fixture.push(
            "",
            "Madame\u{202f}Éloane Terval",
            " précise son propos.\r\n",
            "person_name",
        );
        let (mut session, report) = fixture.inspect();
        assert_eq!(count_automatic(&report), 2);
        assert!(report.identifier_reviews().is_empty());
        assert_round_trip(&fixture, &mut session, report);
    }

    #[test]
    fn exact_full_homonyms_explicitly_distinguished_keep_every_protection_in_review() {
        let mut fixture = Fixture::default();
        fixture.push(
            "Mme ",
            "Claude Terval",
            " n’est pas la même personne que Mme ",
            "person_name",
        );
        fixture.push("", "Claude Terval", ".\n", "person_name");
        let (_, report) = fixture.inspect();
        assert_eq!(count_automatic(&report), 0);
        assert_eq!(report.identifier_reviews().len(), 2);
    }

    #[test]
    fn compound_titled_surnames_use_an_established_unique_full_owner_not_the_surname_alone() {
        let mut fixture = Fixture::default();
        fixture.push("Mme ", "Éloane Le Gall", " parle.\r\n", "person_name");
        for index in 0..50 {
            fixture.push(
                if index % 2 == 0 {
                    "Mme\u{a0}"
                } else {
                    "Madame "
                },
                "Le Gall",
                " répond.\r\n",
                "last_name",
            );
        }
        fixture.push("M. ", "Le Gall", " donne un autre avis.\r\n", "last_name");
        let (mut session, report) = fixture.inspect();
        assert_eq!(count_automatic(&report), 51);
        assert_eq!(report.identifier_reviews().len(), 1);
        assert_round_trip(&fixture, &mut session, report);
    }

    #[test]
    fn surname_only_does_not_establish_a_holder_even_after_forty_occurrences() {
        let mut fixture = Fixture::default();
        for _ in 0..40 {
            fixture.push("Monsieur ", "Terval", " répond.\n", "last_name");
        }
        let (_, report) = fixture.inspect();
        assert_eq!(count_automatic(&report), 0);
        assert_eq!(report.identifier_reviews().len(), 40);
    }

    #[test]
    fn parent_and_child_same_surname_both_keep_their_full_identity_without_short_auto_link() {
        let mut fixture = Fixture::default();
        fixture.push("Mme ", "Éloane Le Gall", " parle.\n", "person_name");
        fixture.push(
            "Mme ",
            "Amandine Le Gall",
            ", sa fille, répond.\n",
            "person_name",
        );
        fixture.push("Mme ", "Le Gall", " précise son propos.\n", "last_name");
        let (mut session, report) = fixture.inspect();
        assert_eq!(count_automatic(&report), 2);
        assert_eq!(report.identifier_reviews().len(), 1);
        assert_round_trip(&fixture, &mut session, report);
    }
}
