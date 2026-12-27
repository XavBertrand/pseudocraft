//! Every value is invented.
use super::super::super::Category;
use super::*;

fn dictionary(pairs: &[(Category, &str, &str)]) -> Dictionary {
    let mut dictionary = Dictionary::default();
    for &(category, pseudonym, original) in pairs {
        dictionary
            .reverse
            .insert(pseudonym.into(), (category, original.into()));
    }
    dictionary
}

fn read(dictionary: &Dictionary, answer: &str) -> String {
    let matcher = AhoCorasick::new(dictionary.reverse.keys()).unwrap();
    restore_markdown(answer, dictionary, Some(&matcher)).plain_text
}

fn case() -> Dictionary {
    use Category::*;
    dictionary(&[
        (Person, "Belcour", "Zorvane"),
        (CaseId, "ref_cd_34", "ref_ab_12"),
        (Address, "7. quai [Bas]", "24. rue des Aulnes"),
        (Organization, "Marbier & Fils", "Quillon & Fils"),
        (Email, "nora@exemple.invalid", "zv@courrier.invalid"),
        (
            Address,
            "3 rue Basse\n75000 Paris",
            "9 rue Haute\n69000 Lyon",
        ),
        (SensitiveData, "DONNEE-PROTEGEE-7F3A", "clé secrète"),
    ])
}

#[test]
fn a_replacement_is_read_however_markdown_writes_it() {
    let dictionary = case();
    for (written, original) in [
        ("ref_cd_34", "ref_ab_12"),
        (r"ref\_cd\_34", "ref_ab_12"),
        (r"DONNEE\-PROTEGEE\-7F3A", "clé secrète"),
        (r"7\. quai \[Bas\]", "24. rue des Aulnes"),
        ("Marbier &amp; Fils", "Quillon & Fils"),
        (r"Marbier \& Fils", "Quillon & Fils"),
        ("Marbier &#38; Fils", "Quillon & Fils"),
        (r"nora\@exemple\.invalid", "zv@courrier.invalid"),
        ("3 rue Basse<br>75000 Paris", "9 rue Haute\n69000 Lyon"),
        ("3 rue Basse<br />75000 Paris", "9 rue Haute\n69000 Lyon"),
        ("3 rue Basse\\\n75000 Paris", "9 rue Haute\n69000 Lyon"),
        ("3 rue Basse 75000 Paris", "9 rue Haute 69000 Lyon"),
    ] {
        for (before, after) in [
            ("Voici ", " — c’est dit.\r\n"),
            ("## ", "\n"),
            ("- ", ""),
            ("<td rowspan=\"1\">", "</td>"),
            ("| ", " |"),
        ] {
            assert_eq!(
                read(&dictionary, &format!("{before}{written}{after}")),
                format!("{before}{original}{after}"),
                "{written}"
            );
        }
    }
}

#[test]
fn only_the_backticks_of_the_copy_leave_with_their_replacement() {
    let dictionary = case();
    for (answer, restored) in [
        ("Voir `ref_cd_34`.", "Voir ref_ab_12."),
        ("`nora@exemple.invalid`,", "zv@courrier.invalid,"),
        // The copy writes the whole linked word as code.
        (
            "`mailto:nora@exemple.invalid;`",
            "mailto:zv@courrier.invalid;",
        ),
        (
            "&#8203;```a ``b`` ref_cd_34```",
            "&#8203;```a ``b`` ref_ab_12```",
        ),
        // Never added by the copy: a plain word, other words in the code, a
        // block, an escaped or a lone backtick.
        ("`Belcour`", "`Zorvane`"),
        ("`DONNEE-PROTEGEE-7F3A`", "`clé secrète`"),
        ("`grep ref_cd_34 fichier`", "`grep ref_ab_12 fichier`"),
        ("```\nref_cd_34\n```", "```\nref_ab_12\n```"),
        ("``ref_cd_34``", "``ref_ab_12``"),
        (r"\`ref_cd_34\`", r"\`ref_ab_12\`"),
        ("`ref_cd_34", "`ref_ab_12"),
        // A code span of the answer without replacement is left alone.
        ("`x_y` et `ref_cd_34`", "`x_y` et ref_ab_12"),
    ] {
        assert_eq!(read(&dictionary, answer), restored, "{answer}");
    }
}

#[test]
fn everything_else_of_the_answer_is_returned_byte_for_byte() {
    let dictionary = case();
    let other = "\u{feff}# T \\_ &amp; <br>\\\r\n`code_x` \\[a\\] &#32;| a \\| b |\r\n";
    assert_eq!(read(&dictionary, other), other);
    assert_eq!(
        read(&dictionary, &format!("{other}Belcour{other}")),
        format!("{other}Zorvane{other}")
    );
}

#[test]
fn a_form_which_could_mean_two_things_is_not_guessed() {
    use Category::*;
    let dictionary = dictionary(&[
        // Two replacements which read the same once unescaped.
        (CaseId, "a_1", "x_1"),
        (CaseId, r"a\_1", "y_1"),
        // A form which is a real value of the case.
        (CaseId, "b_2", "x_2"),
        (CaseId, "c_3", r"b\_2"),
        // Another replacement: the exact one wins.
        (CaseId, "d&amp;4", "x_4"),
        (CaseId, "d&4", "y_4"),
    ]);
    assert_eq!(read(&dictionary, r"a\__1 a\\_1"), r"a\__1 a\\_1");
    assert_eq!(read(&dictionary, "a_1"), "x_1");
    assert_eq!(read(&dictionary, r"a\_1"), "y_1");
    assert_eq!(read(&dictionary, r"b\_2"), r"b\_2");
    assert_eq!(read(&dictionary, "d&amp;4 d&4"), "x_4 y_4");
    assert_eq!(read(&dictionary, "d&#38;4"), "d&#38;4");
}

#[test]
fn a_longer_escaped_replacement_is_not_cut_by_a_shorter_one() {
    use Category::*;
    let dictionary = dictionary(&[
        (Person, "Belcour", "Zorvane"),
        (Address, "7. rue Belcour", "24 quai Vorn"),
    ]);
    assert_eq!(read(&dictionary, r"7\. rue Belcour"), "24 quai Vorn");
}
