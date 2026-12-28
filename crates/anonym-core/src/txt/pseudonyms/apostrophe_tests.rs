use super::{
    AhoCorasick, Category, Dictionary, RestoreSearch, markdown_forms::restore_markdown, matcher,
    restore, restore_reflowed,
};

const MARKS: [char; 4] = ['\'', '’', '‘', 'ʼ'];

fn dictionary(pairs: &[(Category, &str, &str)]) -> (Dictionary, AhoCorasick) {
    let mut dictionary = Dictionary::default();
    for &(category, pseudonym, original) in pairs {
        dictionary
            .reverse
            .insert(pseudonym.to_owned(), (category, original.to_owned()));
    }
    let matcher = matcher(dictionary.reverse.keys()).unwrap();
    (dictionary, matcher)
}

/// Every reading of pasted text, and the places of a document.
fn readings(input: &str, dictionary: &Dictionary, matcher: &AhoCorasick) -> [String; 4] {
    let search = RestoreSearch::new(dictionary, Some(matcher), false);
    let mut document = input.to_owned();
    for place in search.find(input).places.iter().rev() {
        document.replace_range(place.range.clone(), &place.original);
    }
    [
        restore(input, dictionary, Some(matcher)).plain_text,
        restore_reflowed(input, dictionary, Some(matcher)).plain_text,
        restore_markdown(input, dictionary, Some(matcher)).plain_text,
        document,
    ]
}

#[test]
fn any_apostrophe_restores_a_replacement_to_the_value_as_it_was() {
    for written in MARKS {
        for original in ["L'Aigle", "L’Aigle"] {
            let (dictionary, matcher) = dictionary(&[
                (Category::Location, &format!("Puy{written}Louvel"), original),
                (
                    Category::Address,
                    &format!("3 rue de l{written}Orme"),
                    "12 rue de l’Église",
                ),
            ]);
            for read in MARKS {
                let input = format!("À Puy{read}Louvel, 3 rue de l{read}Orme.");
                for output in readings(&input, &dictionary, &matcher) {
                    assert_eq!(
                        output,
                        format!("À {original}, 12 rue de l’Église."),
                        "{written} {read}"
                    );
                }
            }
        }
    }
}

#[test]
fn replacements_which_differ_only_by_their_apostrophe_are_not_guessed() {
    let (dictionary, matcher) = dictionary(&[
        (Category::Location, "Puy'Louvel", "Vernet"),
        (Category::Location, "Puy’Louvel", "Estrée"),
    ]);
    // Written exactly as one of them, it is that one.
    for (input, value) in [("Puy'Louvel", "Vernet"), ("Puy’Louvel", "Estrée")] {
        for output in readings(input, &dictionary, &matcher) {
            assert_eq!(output, value);
        }
    }
    // Written as neither: left as it is, and a question for a document.
    for output in readings("Puy‘Louvel", &dictionary, &matcher) {
        assert_eq!(output, "Puy‘Louvel");
    }
    let found = RestoreSearch::new(&dictionary, Some(&matcher), false).find("Puy‘Louvel");
    assert_eq!(found.doubtful.len(), 1);
    assert_eq!(found.doubtful[0].links.len(), 2);
}
