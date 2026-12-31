//! The correction of any passage into any category. What the passage designates
//! is replaced everywhere as the chosen category, or behind a neutral mask when
//! its writing cannot be one. Nothing here ever shows more than before.
use super::*;
use crate::txt::{export_guard::residual_words, nominal_dictionary::standard_policy, rules};

/// What a corrected passage designates.
enum Thing {
    /// A spelling and every spelling which shares its pseudonym.
    Name(BTreeSet<String>),
    /// One replaced value.
    Value(ValueKind, String),
    /// A row of the rules or of the model.
    Row(Category),
    /// A kept value or plain words.
    Words,
}

struct Target {
    thing: Thing,
    /// Every place the choice applies to, sorted and apart.
    spans: Vec<ByteSpan>,
    category: Recategory,
    /// A fictitious writing is asked for, however the passage is written.
    alias: bool,
}

/// What `span` says without the articles before it, which stay written, where
/// nothing replaces them yet.
fn without_article(text: &str, computed: &Computed, span: ByteSpan) -> ByteSpan {
    let mut start = span.start;
    while let Some(rest) = text.get(start..span.end) {
        let article = ["l'", "l’", "d'", "d’"]
            .iter()
            .find_map(|elided| {
                let head = rest.get(..elided.len())?;
                (head.to_lowercase() == *elided).then_some(elided.len())
            })
            .or_else(|| {
                let word = rest.split(char::is_whitespace).next()?;
                ["le", "la", "les", "du", "des", "de", "au", "aux"]
                    .contains(&word.to_lowercase().as_str())
                    .then(|| rest.len() - rest[word.len()..].trim_start().len())
            });
        match article {
            Some(length) if rest[length..].contains(char::is_alphabetic) => start += length,
            _ => break,
        }
    }
    let dropped = ByteSpan {
        start: span.start,
        end: start,
    };
    if covered(computed).any(|other| overlaps(other, dropped)) {
        return span;
    }
    ByteSpan {
        start,
        end: span.end,
    }
}

/// Words a surname can stand for.
fn can_be_surname(surface: &str) -> bool {
    surface.contains(char::is_alphabetic)
        && !surface.contains(|c: char| c.is_numeric() || c == '@' || c == '\n' || c == '\r')
        && surface.split_whitespace().all(name_component)
}

fn meets(spans: &[ByteSpan], others: &[ByteSpan]) -> bool {
    spans
        .iter()
        .any(|&a| others.iter().any(|&b| overlaps(a, b)))
}

/// The other places where the same words are written, capitals aside: exactly
/// so, or again with a capital. With `any_capitals`, in small letters too.
fn writings(text: &str, seed: ByteSpan, any_capitals: bool) -> Vec<ByteSpan> {
    let words = residual_words(text);
    let within: Vec<&(usize, usize, String)> = words
        .iter()
        .filter(|w| seed.start <= w.0 && w.1 <= seed.end)
        .collect();
    let (Some(first), Some(last)) = (within.first(), within.last()) else {
        return Vec::new();
    };
    // Without the punctuation taken with the passage.
    let written = &text[first.0..last.1];
    let wanted: Vec<&str> = within.iter().map(|w| w.2.as_str()).collect();
    words
        .windows(wanted.len())
        .filter(|window| {
            window
                .iter()
                .map(|w| w.2.as_str())
                .eq(wanted.iter().copied())
        })
        .map(|window| ByteSpan {
            start: window[0].0,
            end: window[window.len() - 1].1,
        })
        // A part of a compound is another word.
        .filter(|&found| {
            let other = &text[found.start..found.end];
            whole_words(text, found) == found
                && (any_capitals || other == written || other.starts_with(char::is_uppercase))
        })
        .collect()
}

fn target(
    text: &str,
    before: &Computed,
    span: ByteSpan,
    category: Recategory,
    left: &[ByteSpan],
) -> Result<Target, TxtError> {
    if !span.slice(text)?.chars().any(char::is_alphanumeric) {
        return Err(TxtError::InvalidSpan);
    }
    let inside = |outer: ByteSpan| outer.start <= span.start && span.end <= outer.end;
    let parts = || before.occurrences.iter().flat_map(|o| &o.parts);
    let (thing, seeds) = if let Some(part) = parts().find(|p| inside(p.span)) {
        let family = family(before, &part.key);
        // A compound holding another name is taken whole.
        let spans = before
            .occurrences
            .iter()
            .filter(|o| o.parts.iter().any(|p| family.contains(&p.key)))
            .map(|o| o.span)
            .collect();
        (Thing::Name(family), spans)
    } else if let Some(slot) = before.policy.slots.iter().find(|s| inside(s.span)) {
        let spans = before
            .policy
            .slots
            .iter()
            .filter(|s| s.kind == slot.kind && s.key == slot.key)
            .map(|s| s.span)
            .collect();
        (Thing::Value(slot.kind, slot.key.clone()), spans)
    } else {
        let row = before
            .standard
            .entities
            .iter()
            .chain(&before.standard.identifier_reviews)
            .find(|d| inside(d.span()));
        match row {
            Some(row) => (Thing::Row(row.category()), vec![row.span()]),
            None => {
                let kept = before.policy.kept.iter().map(|k| k.0).find(|&s| inside(s));
                (Thing::Words, vec![kept.unwrap_or(span)])
            }
        }
    };
    let taken = taken(before);
    let mut spans: Vec<ByteSpan> = seeds
        .iter()
        .map(|&seed| grown(text, seed, &taken))
        .collect();
    // The finder of names already reads every writing of a name.
    if !matches!(thing, Thing::Name(_)) {
        let others: Vec<ByteSpan> = spans
            .iter()
            .flat_map(|&seed| {
                // A word hidden as something else is hidden however it is
                // capitalized, unless the user left that writing.
                let other = category == Recategory::Other;
                writings(text, seed, other)
                    .into_iter()
                    .filter(move |&found| {
                        !other
                            || text[found.start..found.end] == text[seed.start..seed.end]
                            || !left_as_chosen(before, left, found)
                    })
            })
            .map(|found| grown(text, found, &taken))
            .collect();
        spans.extend(others);
    }
    // The last control reads every writing of a replaced day.
    if category == Recategory::Date {
        let days: Vec<ByteSpan> = spans
            .iter()
            .filter_map(|s| standard_policy::day_written(&text[s.start..s.end]))
            .flat_map(|date| standard_policy::writings(text, date))
            .map(|found| grown(text, found, &taken))
            .collect();
        spans.extend(days);
    }
    spans.sort_unstable();
    spans.dedup_by(|next, kept| {
        let merged = overlaps(*kept, *next);
        if merged {
            kept.end = kept.end.max(next.end);
        }
        merged
    });
    Ok(Target {
        thing,
        spans,
        category,
        alias: false,
    })
}

/// Whether the dictionary replaces every letter of the range.
fn named(text: &str, computed: &Computed, span: ByteSpan) -> bool {
    text[span.start..span.end]
        .char_indices()
        .filter(|(_, c)| c.is_alphanumeric())
        .all(|(at, _)| {
            let at = span.start + at;
            computed
                .occurrences
                .iter()
                .any(|o| o.span.start <= at && at < o.span.end)
        })
}

/// Has the dictionary take the passages said to be persons, where their words
/// can be names, and returns those given to it. What another choice said of
/// them gives way.
fn say_names(
    text: &str,
    before: &Computed,
    targets: &[Target],
    next: &mut Applied,
) -> Vec<ByteSpan> {
    let words = tokens::words(text);
    let mut persons = Vec::new();
    for target in targets {
        match (&target.thing, target.category) {
            (Thing::Name(family), Recategory::Person) => {
                next.accepted.extend(family.iter().cloned());
            }
            (_, Recategory::Person) => persons.extend(target.spans.iter().copied().filter(|&s| {
                all_names(text, &words, s) && tokens::upper_initial(&text[s.start..s.end])
            })),
            _ => {}
        }
    }
    if persons.is_empty() {
        return persons;
    }
    let apart = |span: &ByteSpan| !persons.iter().any(|&p| overlaps(p, *span));
    for &span in &persons {
        let written = &text[span.start..span.end];
        for word in tokens::words(written) {
            next.rejected
                .remove(&tokens::key(&written[word.start..word.end]));
        }
    }
    next.values.keep.retain(apart);
    next.values.replace.retain(apart);
    next.values.places.retain(apart);
    next.values.organizations.retain(apart);
    next.held
        .extend(before.policy.slots.iter().map(|s| s.span).filter(apart));
    next.added.extend(&persons);
    persons
}

/// How a written value can be replaced under a category.
enum Writing {
    /// One key per value, as the rules of values do.
    Value(ValueKind, String),
    /// A token or a fictitious value of this kind, one per writing.
    Row(Category),
    /// Nothing of that category can be written like this.
    Neutral,
}

fn writing(surface: &str, thing: &Thing, category: Recategory) -> Writing {
    let digits = surface.chars().filter(char::is_ascii_digit).count();
    let lettered = surface.chars().any(char::is_alphabetic);
    // A writing of a value keeps the key which gathers it.
    let key = |fresh: String| match thing {
        Thing::Value(_, key) => key.clone(),
        _ => fresh,
    };
    let suits = match category {
        Recategory::Place | Recategory::Organization => {
            // A number or a sign is no place and no organization.
            (lettered && !surface.contains(|c: char| c.is_numeric() || c == '@')).then(|| {
                let kind = match category {
                    Recategory::Place => ValueKind::Place,
                    _ => ValueKind::Organization,
                };
                Writing::Value(kind, key(places::key(surface)))
            })
        }
        Recategory::Date => standard_policy::day_written(surface)
            .map(|date| Writing::Value(ValueKind::Date, date.to_string())),
        // Only the digits of a reference change: a word in it would stay.
        Recategory::Reference => (digits > 0
            && surface
                .split(|c: char| !c.is_alphabetic())
                .all(|run| run.chars().count() <= 3))
        .then(|| {
            let parts: Vec<String> = residual_words(surface).into_iter().map(|w| w.2).collect();
            Writing::Value(ValueKind::CaseId, parts.join("/"))
        }),
        // A way word alone would stay readable in any fictitious street.
        Recategory::Address => standard_policy::way_end(surface)
            .is_some_and(|end| surface[end..].contains(char::is_alphanumeric))
            .then_some(Writing::Row(Category::Address)),
        Recategory::Phone => ((6..=15).contains(&digits)
            && surface
                .chars()
                .all(|c| c.is_ascii_digit() || c.is_whitespace() || "+.-()".contains(c)))
        .then_some(Writing::Row(Category::PhoneNumber)),
        Recategory::Email => (!surface.contains(char::is_whitespace)
            && surface
                .split_once('@')
                .is_some_and(|(user, host)| !user.is_empty() && host.contains('.')))
        .then_some(Writing::Row(Category::Email)),
        Recategory::OfficialNumber => match thing {
            Thing::Row(
                origin @ (Category::Iban
                | Category::Nir
                | Category::CreditCard
                | Category::BankAccount
                | Category::Siren
                | Category::Siret
                | Category::Passport
                | Category::LicensePlate
                | Category::DrivingLicence
                | Category::IdentityCard
                | Category::EmployeeId
                | Category::StudentId),
            ) => Some(Writing::Row(*origin)),
            _ => None,
        },
        Recategory::Person | Recategory::Other => None,
    };
    suits.unwrap_or(Writing::Neutral)
}

/// Replaces one target of `computed` as the user says. `given` are the passages
/// the dictionary was asked to take, `proven` the accounts the rewrite requires
/// under their own category.
fn repose(
    text: &str,
    computed: &mut Computed,
    target: &Target,
    given: &[ByteSpan],
    proven: &[(ByteSpan, Category)],
) {
    for &span in &target.spans {
        computed.chosen.push((span, target.category));
        if let Some(&(_, category)) = proven.iter().find(|p| p.0 == span) {
            clear(computed, span);
            put(computed, span, category);
            continue;
        }
        let surface = &text[span.start..span.end];
        if target.category == Recategory::Person {
            // A value the dictionary leaves to another rule keeps its
            // replacement: a town written after its postcode stays one.
            let held = given.contains(&span)
                && computed
                    .policy
                    .slots
                    .iter()
                    .any(|s| s.span.start <= span.start && span.end <= s.span.end);
            if named(text, computed, span) {
                computed.corrected.push(span);
            } else if held {
            } else if target.alias && can_be_surname(surface) {
                say_value(computed, span, ValueKind::PersonAlias, places::key(surface));
            } else {
                mask(computed, span);
            }
            continue;
        }
        match writing(surface, &target.thing, target.category) {
            Writing::Value(kind, key) => say_value(computed, span, kind, key),
            Writing::Row(category) => {
                clear(computed, span);
                put(computed, span, category);
            }
            Writing::Neutral
                if target.alias
                    && target.category == Recategory::Address
                    && surface.contains(char::is_alphabetic)
                    && !surface.contains('@') =>
            {
                say_value(
                    computed,
                    span,
                    ValueKind::AddressAlias,
                    places::key(surface),
                );
            }
            Writing::Neutral => mask(computed, span),
        }
    }
}

fn say_value(computed: &mut Computed, span: ByteSpan, kind: ValueKind, key: String) {
    clear(computed, span);
    computed.policy.slots.push(ValueSlot { span, kind, key });
    computed.policy.slots.sort_by_key(|s| s.span);
    // Only once cleared: clearing forgets the mark too.
    computed.corrected.push(span);
}

/// Whether the target already is what it is said to be, with nothing to ask.
fn already(target: &Target) -> bool {
    use Recategory as To;
    use ValueKind as Kind;
    matches!(
        (&target.thing, target.category),
        (Thing::Name(_), To::Person)
            | (Thing::Value(Kind::Place | Kind::Department, _), To::Place)
            | (Thing::Value(Kind::Organization, _), To::Organization)
            | (Thing::Value(Kind::Date | Kind::BirthDate, _), To::Date)
            | (Thing::Value(Kind::CaseId, _), To::Reference)
            | (
                Thing::Value(Kind::Street | Kind::PostalCode | Kind::AddressLine, _),
                To::Address
            )
    )
}

pub(super) fn apply(
    input: &[u8],
    report: &DetectionReport,
    applied: &Applied,
    known: Option<&Computed>,
) -> Result<Computed, TxtError> {
    let (text, _) = decode(input)?;
    let before = match known {
        Some(computed) => computed.clone(),
        None => compute(input, report, applied)?,
    };
    let mut targets = Vec::<Target>::new();
    for &(span, category) in &applied.recategorized {
        let alias = applied.aliased.contains(&span)
            && matches!(
                category,
                Recategory::Person
                    | Recategory::Place
                    | Recategory::Organization
                    | Recategory::Address
            );
        let said = if alias {
            without_article(text, &before, span)
        } else {
            span
        };
        let next = Target {
            alias,
            ..target(text, &before, said, category, &applied.left)?
        };
        targets.retain(|earlier| !meets(&earlier.spans, &next.spans));
        targets.push(next);
    }
    let iban = rules::iban_amount_boundaries(text)?;
    let proven: Vec<(ByteSpan, Category)> = iban
        .splits
        .into_iter()
        .map(|s| (s, Category::Iban))
        .chain(
            iban.malformed
                .into_iter()
                .map(|s| (s, Category::SensitiveData)),
        )
        .collect();
    let finish = |mut after: Computed, given: &[ByteSpan]| {
        for target in &targets {
            if already(target) {
                after
                    .chosen
                    .extend(target.spans.iter().map(|&s| (s, target.category)));
            } else {
                repose(text, &mut after, target, given, &proven);
            }
        }
        after.chosen.sort_unstable_by_key(|c| c.0);
        after.corrected.sort_unstable();
        after.corrected.dedup();
        hide(text, &mut after, &applied.passages, &applied.left)?;
        check(text, &before, &after)?;
        Ok(after)
    };
    let mut next = applied.clone();
    let given = say_names(text, &before, &targets, &mut next);
    let named = compute(input, report, &next).and_then(|after| finish(after, &given));
    match named {
        // Words the dictionary cannot take without showing something else are
        // masked.
        Err(TxtError::InvalidSpan) if !given.is_empty() => {
            finish(compute(input, report, applied)?, &[])
        }
        result => result,
    }
}
