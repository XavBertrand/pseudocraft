//! Which reservoir each key draws from, and the pseudonym base it receives.
//! A role is never a question.
use super::{
    super::ByteSpan,
    admission::Admission,
    lexicon,
    tokens::{self, accent_key, key},
};
use crate::txt::surface::lexical_canonical;
use std::collections::{BTreeMap, BTreeSet};

/// INSEE share from which a given name is treated as one gender.
const GENDER_SHARE: f32 = 0.9;

#[derive(Clone, Copy, Debug, Eq, PartialEq, serde::Serialize)]
pub(in crate::txt) enum Gender {
    Feminine,
    Masculine,
    Unknown,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, serde::Serialize)]
pub(in crate::txt) enum Role {
    Given(Gender),
    Surname,
    Ambivalent,
}

#[derive(Default)]
struct Positions {
    first: bool,
    last: bool,
    in_name: bool,
}

fn positions(text: &str, admission: &Admission) -> BTreeMap<String, Positions> {
    let mut found = BTreeMap::<String, Positions>::new();
    for seed in &admission.seeds {
        // Refused words (titles, legal terms) are not part of the written name.
        let name: Vec<Vec<String>> = seed
            .words
            .iter()
            .filter_map(|&word| {
                let keys: Vec<String> = std::iter::once(word)
                    .chain(tokens::parts(text, word))
                    .map(|span| key(&text[span.start..span.end]))
                    .filter(|k| admission.keys.contains_key(k))
                    .collect();
                (!keys.is_empty()).then_some(keys)
            })
            .collect();
        if name.len() < 2 {
            continue;
        }
        for (i, keys) in name.iter().enumerate() {
            for k in keys {
                let at = found.entry(k.clone()).or_default();
                at.first |= i == 0;
                at.last |= i + 1 == name.len();
                at.in_name = true;
            }
        }
    }
    found
}

/// Gender a civil title written just before the name states, if any.
fn civility(before: &str) -> Option<Gender> {
    let word = before
        .trim_end()
        .rsplit(char::is_whitespace)
        .next()
        .map(key)?;
    match word.as_str() {
        "m." | "monsieur" => Some(Gender::Masculine),
        "mme" | "madame" | "mlle" | "mademoiselle" => Some(Gender::Feminine),
        _ => None,
    }
}

fn gender(text: &str, key: &str, occurrences: &[ByteSpan]) -> Gender {
    match lexicon::female_share(key) {
        Some(share) if share >= GENDER_SHARE => Gender::Feminine,
        Some(share) if share <= 1.0 - GENDER_SHARE => Gender::Masculine,
        _ => {
            let stated: Vec<Gender> = occurrences
                .iter()
                .filter_map(|span| civility(&text[..span.start]))
                .collect();
            match stated.first() {
                Some(&first) if stated.iter().all(|&g| g == first) => first,
                _ => Gender::Unknown,
            }
        }
    }
}

/// `occurrences` lists the written spans of each key.
pub(super) fn roles(
    text: &str,
    admission: &Admission,
    occurrences: &BTreeMap<String, Vec<ByteSpan>>,
) -> BTreeMap<String, Role> {
    let positions = positions(text, admission);
    admission
        .keys
        .keys()
        .map(|k: &String| {
            let listed = lexicon::female_share(k).is_some();
            let at = positions.get(k);
            let first = at.is_some_and(|p| p.first);
            let last = at.is_some_and(|p| p.last);
            let written = occurrences.get(k).map_or(&[][..], Vec::as_slice);
            let given = || Role::Given(gender(text, k, written));
            let role = match (first, last) {
                (true, false) => given(),
                // A listed given name written last may be either.
                (false, true) if !listed => Role::Surname,
                (false, false) if listed && !at.is_some_and(|p| p.in_name) => given(),
                _ => Role::Ambivalent,
            };
            (k.clone(), role)
        })
        .collect()
}

/// The pseudonym base of every new key. Accent variants of one spelling share a
/// base and render it with and without its accents. `reservoir` lists the pools
/// of a role, the second one used once the first is spent, `start` seeds the walk through it, and `free` accepts a base whose
/// canonical form collides with nothing.
pub(in crate::txt) fn bases(
    roles: &BTreeMap<String, Role>,
    reservoir: impl Fn(Role) -> [&'static [&'static str]; 2],
    start: impl Fn(&str) -> usize,
    free: impl Fn(&str) -> bool,
) -> Option<BTreeMap<String, String>> {
    let mut groups = BTreeMap::<String, Vec<&String>>::new();
    for k in roles.keys() {
        groups.entry(accent_key(k)).or_default().push(k);
    }
    let mut taken = BTreeSet::new();
    let mut bases = BTreeMap::new();
    for (plain, mut members) in groups {
        let role = roles[members[0]];
        let seed = start(&plain);
        let walk = || {
            reservoir(role).into_iter().flat_map(|pool| {
                let from = seed % pool.len().max(1);
                (0..pool.len()).map(move |i| pool[(from + i) % pool.len()])
            })
        };
        let open = |base: &str, taken: &BTreeSet<String>| {
            let canonical = lexical_canonical(base);
            !taken.contains(&canonical) && free(&canonical)
        };
        // One accented and one plain spelling can share a base reversibly.
        let accented = members.iter().position(|&k| *k != plain);
        let bare = members.iter().position(|&k| *k == plain);
        if let (Some(accented), Some(bare)) = (accented, bare) {
            let shared = walk().find(|base| {
                let stripped = strip_accents(base);
                stripped != *base && open(base, &taken) && open(&stripped, &taken)
            });
            if let Some(base) = shared {
                let (accented, bare) = (members[accented], members[bare]);
                for (k, value) in [(accented, base.to_owned()), (bare, strip_accents(base))] {
                    taken.insert(lexical_canonical(&value));
                    bases.insert(k.clone(), value);
                }
                members.retain(|&k| k != accented && k != bare);
            }
        }
        for k in members {
            let base = walk().find(|base| open(base, &taken))?;
            taken.insert(lexical_canonical(base));
            bases.insert(k.clone(), base.to_owned());
        }
    }
    Some(bases)
}

/// The same name without its diacritics, case kept.
pub(in crate::txt) fn strip_accents(name: &str) -> String {
    use unicode_normalization_alignments::{UnicodeNormalization, char::is_combining_mark};
    name.nfd()
        .filter_map(|(c, _)| (!is_combining_mark(c)).then_some(c))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::{
        super::admission::{Status, admit},
        super::seeds::tests::evidence,
        *,
    };

    fn role(text: &str, seen: &[(&str, f32)], name: &str) -> Role {
        let admission = admit(text, &evidence(text, seen), &[]).unwrap();
        roles(text, &admission, &BTreeMap::new())[&key(name)]
    }

    #[test]
    fn positions_in_written_names_choose_the_reservoir() {
        let text = "Pauline Xyzor a signé. M. Zentil répond.";
        assert_eq!(
            role(text, &[], "Pauline"),
            Role::Given(Gender::Feminine)
        );
        assert_eq!(role(text, &[], "Xyzor"), Role::Surname);
        assert_eq!(role(text, &[], "Zentil"), Role::Ambivalent);
    }

    #[test]
    fn a_listed_given_name_written_as_surname_is_ambivalent() {
        let text = "Mme Pauline Martin et M. Martin Xyzor signent. Zyra Pauline aussi.";
        let admission = admit(text, &evidence(text, &[("Zyra Pauline", 0.9)]), &[]).unwrap();
        assert_eq!(admission.keys[&key("Martin")], Status::Auto);
        let roles = roles(text, &admission, &BTreeMap::new());
        assert_eq!(roles[&key("Martin")], Role::Ambivalent);
        // Written last even once, a listed given name is never only a surname.
        assert_eq!(roles[&key("Pauline")], Role::Ambivalent);
        let text = "Qorvex Martin signe.";
        assert_eq!(role(text, &[("Qorvex Martin", 0.9)], "Martin"), Role::Ambivalent);
    }

    #[test]
    fn accent_variants_share_a_base_with_distinct_renderings() {
        const POOL: &[&str] = &["Martin", "Gérard", "Benoît"];
        let roles: BTreeMap<_, _> = [("hervé", Role::Ambivalent), ("herve", Role::Ambivalent)]
            .map(|(k, r)| (k.to_owned(), r))
            .into();
        let chosen = bases(&roles, |_| [POOL, &[]], |_| 0, |_| true).unwrap();
        assert_eq!(chosen["hervé"], "Gérard");
        assert_eq!(chosen["herve"], "Gerard");
        // A collision of either spelling moves both to another base.
        let chosen = bases(&roles, |_| [POOL, &[]], |_| 0, |word| word != "gerard").unwrap();
        assert_eq!((&*chosen["hervé"], &*chosen["herve"]), ("Benoît", "Benoit"));
        assert!(bases(&roles, |_| [POOL, &[]], |_| 0, |_| false).is_none());
    }
}
