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
    assert_eq!(
        rebuilt("JEAN BELLIARD", &search.find("JEAN BELLIARD")),
        "PAUL VERNET"
    );
    for (input, value) in [
        ("BELLIARDS", "VERNET"),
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

fn restored(search: &RestoreSearch<'_>, input: &str) -> (String, Vec<String>) {
    let found = search.find(input);
    let asked = found.doubtful.iter().map(|p| p.original.clone()).collect();
    (rebuilt(input, &found), asked)
}

#[test]
fn a_value_written_another_way_is_the_same_value() {
    let (dictionary, matcher) = dictionary(&[
        (Category::Date, "05/04/1984", "12/05/1984"),
        (Category::Date, "09/08/1990", "1er f\u{e9}vrier 1990"),
        (Category::PhoneNumber, "00 52 27 59 33", "01 99 00 41 27"),
        (Category::Siret, "73282932000074", "55208131766522"),
        (
            Category::Iban,
            "FR76 3000 6000 0112 3456 7890 189",
            "FR14 2004 1010 0505 0001 3M02 606",
        ),
        (
            Category::Nir,
            "1 84 05 75 123 456 78",
            "2 79 11 33 063 021 44",
        ),
    ]);
    let search = RestoreSearch::new(&dictionary, Some(&matcher), false);
    for (input, expected) in [
        ("5 avril 1984", "12 mai 1984"),
        ("le 05.04.1984.", "le 12.05.1984."),
        ("5/4/1984", "12/5/1984"),
        ("1984-04-05", "1984-05-12"),
        ("5 AVRIL 1984", "12 MAI 1984"),
        ("9 ao\u{fb}t 1990", "1er f\u{e9}vrier 1990"),
        ("9 Aout 1990", "1er Fevrier 1990"),
        ("00.52.27.59.33", "01.99.00.41.27"),
        ("0052275933", "0199004127"),
        ("+33 52 27 59 33", "+33 52 27 59 33"),
        ("732 829 320 00074", "552 081 317 66522"),
        ("FR7630006000011234567890189", "FR1420041010050500013M02606"),
        ("1840575123456 78", "2791133063021 44"),
    ] {
        assert_eq!(
            restored(&search, input),
            (expected.to_owned(), vec![]),
            "{input}"
        );
    }
    // Without its century, one date only can be meant.
    assert_eq!(
        restored(&search, "le 05/04/84"),
        ("le 12/05/84".to_owned(), vec![])
    );
    for other in [
        "15/04/1984",
        "05/04/19840",
        "100.52.27.59.33",
        "A0052275933",
    ] {
        assert_eq!(
            restored(&search, other),
            (other.to_owned(), vec![]),
            "{other}"
        );
    }
}

#[test]
fn a_telephone_number_keeps_its_country_code() {
    let (dictionary, matcher) =
        dictionary(&[(Category::PhoneNumber, "06 39 98 12 34", "07 00 11 22 33")]);
    let search = RestoreSearch::new(&dictionary, Some(&matcher), false);
    for (input, expected) in [
        ("+33 6 39 98 12 34", "+33 7 00 11 22 33"),
        ("+33 (0)6 39 98 12 34", "+33 (0)7 00 11 22 33"),
        ("0033639981234", "0033700112233"),
        // Spaced, the whole real number is written, as before.
        ("00 33 6 39 98 12 34", "07 00 11 22 33"),
    ] {
        assert_eq!(restored(&search, input).0, expected, "{input}");
    }
}

#[test]
fn a_national_replacement_starting_00_33_is_not_the_country_code() {
    let (dictionary, matcher) =
        dictionary(&[(Category::PhoneNumber, "00 33 76 38 72", "01 99 00 41 27")]);
    let search = RestoreSearch::new(&dictionary, Some(&matcher), false);
    for (input, expected) in [
        ("00.33.76.38.72", "01.99.00.41.27"),
        // Unbreakable spaces are only typography: the value as the dossier has it.
        ("00\u{a0}33\u{a0}76\u{a0}38\u{a0}72", "01 99 00 41 27"),
        ("00-33-76-38-72", "01-99-00-41-27"),
        ("0033763872", "0199004127"),
    ] {
        assert_eq!(restored(&search, input).0, expected, "{input}");
    }
}

#[test]
fn a_value_of_two_meanings_or_a_real_one_is_asked() {
    let (dictionary, matcher) = dictionary(&[
        (Category::Date, "05/04/1984", "12/05/1984"),
        (Category::Date, "5 avril 1984", "3 juin 1970"),
        (Category::Person, "Bastin", "Marcadec"),
        (Category::Person, "BASTIN", "Lorin"),
        (Category::Date, "3 juin 1970", "7 juillet 1960"),
    ]);
    let search = RestoreSearch::new(&dictionary, Some(&matcher), false);
    for input in ["05.04.1984", "03/06/1970", "Bastin\u{e9}"] {
        let found = search.find(input);
        assert!(found.places.is_empty(), "{input}: {found:?}");
    }
    assert_eq!(restored(&search, "05.04.1984").1.len(), 1);
    assert_eq!(restored(&search, "03/06/1970").1.len(), 1);
}

#[test]
fn names_in_capitals_and_initials() {
    let (dictionary, matcher) = dictionary(&[
        (Category::Person, "Bastin", "Marcad\u{e9}c"),
        (Category::Person, "Ghislaine", "Sol\u{e8}ne"),
        (Category::Location, "Val\u{e9}mont", "\u{c9}pinay"),
    ]);
    let search = RestoreSearch::new(&dictionary, Some(&matcher), false);
    for (input, expected) in [
        ("Mme BASTIN", "Mme MARCAD\u{c9}C"),
        ("Ghislaine BASTIN", "Sol\u{e8}ne MARCAD\u{c9}C"),
        ("VALEMONT et VAL\u{c9}MONT", "\u{c9}PINAY et \u{c9}PINAY"),
    ] {
        assert_eq!(restored(&search, input).0, expected, "{input}");
    }
    let (text, asked) = restored(&search, "G. Bastin");
    assert_eq!(text, "G. Marcad\u{e9}c");
    assert_eq!(asked, ["S. Marcad\u{e9}c"]);
    assert!(restored(&search, "Z. Bastin").1.is_empty());
}

#[test]
fn lines_of_a_value_apart_or_joined_are_asked() {
    let (dictionary, matcher) = dictionary(&[(
        Category::Address,
        "3 rue des Ormes\n74200 Valombre",
        "17 rue des Tilleuls\n74210 Vornelles",
    )]);
    let search = RestoreSearch::new(&dictionary, Some(&matcher), false);
    // The whole value with its lines joined is itself.
    assert_eq!(
        restored(&search, "3 rue des Ormes, 74200 Valombre"),
        ("17 rue des Tilleuls, 74210 Vornelles".to_owned(), vec![])
    );
    for (input, value) in [
        ("au 3 rue des Ormes", "17 rue des Tilleuls"),
        ("74200 Valombre", "74210 Vornelles"),
    ] {
        let (text, asked) = restored(&search, input);
        assert_eq!(
            (text.as_str(), asked.as_slice()),
            (input, &[value.to_owned()][..])
        );
    }
}

#[test]
fn an_initial_of_several_given_names_offers_each_and_prefers_none() {
    let (dictionary, matcher) = dictionary(&[
        (Category::Person, "Bastin", "Marcad\u{e9}c"),
        (Category::Person, "Ghislaine", "Sol\u{e8}ne"),
        (Category::Person, "Gabriel", "Yannick"),
        (Category::Person, "Gilles", "Sami"),
    ]);
    let search = RestoreSearch::new(&dictionary, Some(&matcher), false);
    let found = search.find("G. Bastin");
    let asked = &found.doubtful[0];
    let mut choices = vec![asked.original.clone()];
    choices.extend(asked.others.clone());
    assert_eq!(choices, ["S. Marcad\u{e9}c", "Y. Marcad\u{e9}c"]);
}

const FAMILY: [(Category, &str, &str); 5] = [
    (Category::Person, "Ducrocq", "Quellanec"),
    (Category::Person, "Demba", "Tibor"),
    (Category::Person, "Dorine", "Ysolde"),
    (Category::Person, "Gaspard", "Aubin"),
    (Category::Person, "Vasseur", "Marec"),
];

/// `FAMILY` with the replacements written side by side since the start.
fn linked(beside: &[(&str, &str)]) -> (Dictionary, AhoCorasick) {
    let (mut dictionary, matcher) = dictionary(&FAMILY);
    dictionary.pairs = Some(
        beside
            .iter()
            .map(|(one, two)| ((*one).to_owned(), (*two).to_owned()))
            .collect(),
    );
    (dictionary, matcher)
}

#[test]
fn a_linked_initial_is_restored_without_a_question() {
    let (dictionary, matcher) = linked(&[("Demba", "Ducrocq"), ("Dorine", "Vasseur")]);
    let search = RestoreSearch::new(&dictionary, Some(&matcher), false);
    for (input, expected) in [
        ("D. Ducrocq", "T. Quellanec"),
        ("Ducrocq puis D. Ducrocq", "Quellanec puis T. Quellanec"),
        ("D.\u{a0}DUCROCQ", "T.\u{a0}QUELLANEC"),
    ] {
        assert_eq!(restored(&search, input), (expected.to_owned(), vec![]));
    }
}

#[test]
fn an_initial_which_is_not_certain_is_asked_with_what_is_known() {
    let known = |a: &str, b: &str| (a.to_owned(), b.to_owned());
    // Two persons of that surname whose given names begin with "D".
    let (dictionary, matcher) = linked(&[("Demba", "Ducrocq"), ("Dorine", "Ducrocq")]);
    let search = RestoreSearch::new(&dictionary, Some(&matcher), false);
    let found = search.find("D. Ducrocq");
    let asked = &found.doubtful[0];
    assert_eq!(asked.original, "T. Quellanec", "{found:?}");
    assert_eq!(asked.others, ["Y. Quellanec"]);
    assert_eq!(
        asked.links,
        [
            known("Demba Ducrocq", "Tibor Quellanec"),
            known("Dorine Ducrocq", "Ysolde Quellanec")
        ]
    );
    // No link to this surname, or a dictionary whose links are not all there.
    for beside in [Some([("Demba", "Vasseur")]), None] {
        let (mut dictionary, matcher) = linked(&[]);
        dictionary.pairs = beside.map(|pairs| {
            pairs
                .into_iter()
                .map(|(a, b)| (a.to_owned(), b.to_owned()))
                .collect()
        });
        let search = RestoreSearch::new(&dictionary, Some(&matcher), false);
        let found = search.find("D. Ducrocq");
        assert_eq!(found.doubtful.len(), 1, "{found:?}");
        assert!(!found.doubtful[0].links.is_empty(), "{found:?}");
    }
}

#[test]
fn a_given_name_seen_beside_no_name_keeps_the_initial_in_doubt() {
    // "Dorine" stands for a first name in "P", written alone, "Nom, Prénom" or
    // in another cell of a table: none of these links it to a surname.
    let mut family = FAMILY.to_vec();
    family[2] = (Category::Person, "Dorine", "Pascal");
    let search_with = |beside: &[(&str, &str)]| {
        let (mut dictionary, matcher) = dictionary(&family);
        dictionary.pairs = Some(
            beside
                .iter()
                .map(|(one, two)| ((*one).to_owned(), (*two).to_owned()))
                .collect(),
        );
        let search = RestoreSearch::new(&dictionary, Some(&matcher), false);
        search.find("D. Ducrocq")
    };
    let found = search_with(&[("Demba", "Ducrocq")]);
    let asked = &found.doubtful[0];
    let mut choices = vec![asked.original.clone()];
    choices.extend(asked.others.clone());
    assert_eq!(choices, ["P. Quellanec", "T. Quellanec"], "{found:?}");
    assert_eq!(
        asked.links,
        [
            ("Demba Ducrocq".to_owned(), "Tibor Quellanec".to_owned()),
            ("Dorine".to_owned(), "Pascal".to_owned())
        ]
    );
    // Placed beside another name, "Dorine" is no longer in the way.
    let found = search_with(&[("Demba", "Ducrocq"), ("Dorine", "Vasseur")]);
    assert!(found.doubtful.is_empty(), "{found:?}");
    assert_eq!(found.places[0].original, "T. Quellanec");
}

#[test]
fn a_name_after_a_common_noun_and_a_hyphen_is_restored() {
    let (dictionary, matcher) = dictionary(&[
        (Category::Person, "Odette", "Camille"),
        (Category::Person, "Mer", "Vernet"),
    ]);
    let search = RestoreSearch::new(&dictionary, Some(&matcher), false);
    let read = |input: &str| rebuilt(input, &search.find(input));
    assert_eq!(
        read("un échange voisin-Odette, puis"),
        "un échange voisin-Camille, puis"
    );
    assert_eq!(read("l\u{2019}ex-Odette."), "l\u{2019}ex-Camille.");
    for other in [
        "Marie-Odette",
        "Boulogne-sur-Mer",
        "voisin-Odette-Rose",
        "2-Odette",
    ] {
        assert_eq!(read(other), other);
    }
}
