use super::*;

fn dictionary(pairs: &[(Category, &str, &str)]) -> (Dictionary, AhoCorasick) {
    let mut dictionary = Dictionary::default();
    for &(category, pseudonym, original) in pairs {
        dictionary
            .reverse
            .insert(pseudonym.to_owned(), (category, original.to_owned()));
    }
    let matcher = AhoCorasick::new(dictionary.reverse.keys()).unwrap();
    (dictionary, matcher)
}

fn pairs() -> Vec<(Category, &'static str, &'static str)> {
    vec![
        (Category::Person, "Jean Belliard", "Paul Vernet"),
        (Category::Person, "Belliard", "Vernet"),
        (Category::Location, "L'Orvale", "L'Estrée"),
        (
            Category::Address,
            "3 rue des Ormes\r\n74200 Valombre",
            "17 rue des Tilleuls\r\n74200 Vornelles",
        ),
    ]
}

/// The places rebuild exactly what pasted text restores.
fn rebuilt(input: &str, found: &RestorePlaces) -> String {
    let mut edits: Vec<(Range<usize>, &str)> = found
        .places
        .iter()
        .map(|p| (p.range.clone(), p.original.as_str()))
        .chain(found.removed.iter().map(|r| (r.clone(), "")))
        .collect();
    edits.sort_by_key(|e| e.0.start);
    let (mut out, mut at) = (String::new(), 0);
    for (range, value) in edits {
        out.push_str(&input[at..range.start]);
        out.push_str(value);
        at = range.end;
    }
    out + &input[at..]
}

#[test]
fn the_places_are_those_of_pasted_text() {
    let (dictionary, matcher) = dictionary(&pairs());
    for markdown in [false, true] {
        let search = RestoreSearch::new(&dictionary, Some(&matcher), markdown);
        for input in [
            "M. Jean Belliard habite à L'Orvale.",
            "Belliard, 3 rue des Ormes 74200 Valombre",
            "3 rue des Ormes\n74200 Valombre",
            "`Jean Belliard` et Jean&#32;Belliard, Jean\\ Belliard",
            "rien à rétablir",
        ] {
            let found = search.find(input);
            let text = if markdown {
                super::super::markdown_forms::restore_markdown(input, &dictionary, Some(&matcher))
            } else {
                super::super::restore_reflowed(input, &dictionary, Some(&matcher))
            };
            assert_eq!(
                rebuilt(input, &found),
                text.plain_text,
                "{input} {markdown}"
            );
        }
    }
}

#[test]
fn typography_is_restored_and_an_altered_name_only_proposed() {
    let (dictionary, matcher) = dictionary(&pairs());
    let search = RestoreSearch::new(&dictionary, Some(&matcher), false);
    let input = "Jean\u{a0}Belliard, L\u{2019}Orvale";
    let found = search.find(input);
    assert_eq!(rebuilt(input, &found), "Paul Vernet, L'Estrée");
    for (input, value) in [
        ("JEAN BELLIARD", "Paul Vernet"),
        ("les Belliards", "Vernet"),
        ("J. Belliard", "P. Vernet"),
        ("chez Jean", "Paul"),
    ] {
        let found = search.find(input);
        let proposed: Vec<_> = found.doubtful.iter().map(|p| p.original.as_str()).collect();
        assert!(proposed.contains(&value), "{input}: {found:?}");
    }
    let found = search.find("Paul Vernet a signé à L'Estrée.");
    assert_eq!(found, RestorePlaces::default());
}

#[test]
fn a_writing_of_two_values_is_never_restored_alone() {
    let (dictionary, matcher) = dictionary(&[
        (Category::Person, "Anne d'Orval", "Lise Marec"),
        (Category::Person, "Anne d\u{2019}Orval", "Rose Kerlan"),
    ]);
    let search = RestoreSearch::new(&dictionary, Some(&matcher), false);
    // Written exactly, each is itself.
    assert_eq!(search.find("Anne d'Orval").places[0].original, "Lise Marec");
    let found = search.find("Anne\u{a0}d'Orval");
    assert!(found.places.is_empty(), "{found:?}");
    assert_eq!(found.doubtful.len(), 1, "{found:?}");
}

/// Pasted text also loses the padding and the mark our copy wrote with its
/// backticks; a document loses the backticks only.
#[test]
fn a_document_only_loses_the_backticks() {
    let (dictionary, matcher) = dictionary(&[(Category::Person, "a_b", "Lise Marec")]);
    let search = RestoreSearch::new(&dictionary, Some(&matcher), true);
    let input = "Voir &#8203;` a_b ` ici";
    let found = search.find(input);
    assert_eq!(
        rebuilt(input, &found),
        "Voir &#8203; Lise Marec  ici",
        "{found:?}"
    );
}
