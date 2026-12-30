//! An answer received as a Word document, restored with the dictionary a real
//! names review built. Every name and value is invented.
use super::*;
use std::collections::BTreeMap;

const PERSON: &str = "Ghislaine Bastin";
const BORN: &str = "12 mai 1984";
const PHONE: &str = "01 99 00 41 27";

fn read(path: &Path) -> String {
    let document = anonym_docx::read(&fs::read(path).unwrap()).unwrap();
    anonym_docx::render(&document, &[]).unwrap().text
}

/// "3 juin 1970" as "03.06.1970".
fn in_figures(date: &str) -> String {
    const MONTHS: [&str; 12] = [
        "janvier",
        "février",
        "mars",
        "avril",
        "mai",
        "juin",
        "juillet",
        "août",
        "septembre",
        "octobre",
        "novembre",
        "décembre",
    ];
    let mut words = date.split_whitespace();
    let day: u32 = words
        .next()
        .unwrap()
        .trim_end_matches("er")
        .parse()
        .unwrap();
    let month = words.next().unwrap().to_lowercase();
    let month = MONTHS.iter().position(|m| *m == month).unwrap() + 1;
    format!("{day:02}.{month:02}.{}", words.next().unwrap())
}

/// A dossier whose dictionary holds a person, a birth date and a telephone.
fn dossier(folder: &Path) -> (Store, String, std::path::PathBuf) {
    let mut store = open(&folder.join("cases.db"));
    let case = store.create_case("synthetique").unwrap().id;
    let path = folder.join("piece.docx");
    let body = paragraph(&format!("Mme {PERSON}, née le {BORN}, est entendue."))
        + &paragraph(&format!("Téléphone : {PHONE}."));
    fs::write(&path, docx(&body)).unwrap();
    let expected = store.case(&case).unwrap().active_revision;
    let mut engine = Injected(&[(PERSON, "person", "person")], None);
    let draft = store
        .txt_inspection(&case, &expected)
        .unwrap()
        .inspect_loaded_names(input(&path), &mut engine)
        .unwrap();
    pdf::keep(&mut store, draft, &[], &folder.join("piece.anon.md"));
    (store, case, path)
}

#[test]
fn an_answer_in_word_is_restored_with_the_dictionary_of_the_dossier() {
    let temp = tempfile::tempdir().unwrap();
    let (mut store, case, original) = dossier(temp.path());
    let given = pseudonym(&mut store, &case, "Ghislaine");
    let surname = pseudonym(&mut store, &case, "Bastin");
    let born = pseudonym(&mut store, &case, BORN);
    let phone = pseudonym(&mut store, &case, PHONE);
    let dotted = phone.replace(' ', ".");
    let initial = given.chars().next().unwrap();
    let answer = temp.path().join("reponse.docx");
    let body = paragraph(&format!("Mme {} atteste.", surname.to_uppercase()))
        + &paragraph(&format!("{given} {surname}, {born}."))
        + &paragraph(&format!("Rappeler au {dotted}."))
        + &paragraph(&format!("Née le {}.", in_figures(&born)))
        + &paragraph(&format!("Signé {initial}. {surname}"));
    fs::write(&answer, docx(&body)).unwrap();

    assert!(store.holds_pseudonyms(&case, &answer).unwrap());
    let revision = store.case(&case).unwrap().active_revision;
    let draft = store
        .inspect_word_restore(&case, &revision, &answer)
        .unwrap();
    let report = &draft.report;
    assert!(
        report.remaining.is_empty() && report.conflicts == 0,
        "{report:?}"
    );
    // The initial too: the dossier wrote this given name beside this surname.
    assert!(report.doubts.is_empty(), "{report:?}");
    // A replacement given name in "G" leaves the initial already right: the
    // surname alone is restored, here and on the full line.
    if initial == 'G' {
        assert!(report.values.contains(&("Bastin".into(), 2)), "{report:?}");
    } else {
        assert!(report.values.iter().any(|(value, _)| value == "G. Bastin"));
    }

    let target = temp.path().join("reponse (noms rétablis).docx");
    let accepted = BTreeMap::new();
    store
        .write_word_restore(&draft, &revision, &target, &accepted, false)
        .unwrap();
    assert_eq!(
        read(&target),
        format!(
            "Mme BASTIN atteste.\n\nGhislaine Bastin, {BORN}.\n\nRappeler au {}.\n\n\
             Née le 12.05.1984.\n\nSigné G. Bastin",
            PHONE.replace(' ', ".")
        )
    );
    // Nothing is left beside the destination, and no record of it is kept.
    let names: Vec<_> = fs::read_dir(temp.path())
        .unwrap()
        .map(|e| e.unwrap().file_name())
        .collect();
    assert!(
        !names.iter().any(|n| n.to_string_lossy().ends_with(".tmp")),
        "{names:?}"
    );
    assert_eq!(store.list_exports(&case).unwrap().len(), 1);
    assert_eq!(store.case(&case).unwrap().active_revision, revision);

    // Neither the original of the dossier nor a text of others holds any.
    assert!(!store.holds_pseudonyms(&case, &original).unwrap());
}

#[test]
fn a_restoration_is_refused_when_anything_changed() {
    let temp = tempfile::tempdir().unwrap();
    let (mut store, case, _) = dossier(temp.path());
    let surname = pseudonym(&mut store, &case, "Bastin");
    let answer = temp.path().join("reponse.docx");
    let written = docx(&paragraph(&format!("Mme {surname} atteste.")));
    fs::write(&answer, &written).unwrap();
    let revision = store.case(&case).unwrap().active_revision;
    let draft = store
        .inspect_word_restore(&case, &revision, &answer)
        .unwrap();
    let none = BTreeMap::new();
    let target = temp.path().join("sortie.docx");
    let write = |store: &Store, revision: &str, target: &Path, replace: bool| {
        store
            .write_word_restore(&draft, revision, target, &none, replace)
            .err()
    };

    let other = store.create_case("autre").unwrap().id;
    let other_revision = store.case(&other).unwrap().active_revision;
    assert!(
        store
            .inspect_word_restore(&other, &revision, &answer)
            .is_err()
    );
    assert!(!store.holds_pseudonyms(&other, &answer).unwrap());
    assert!(write(&store, &other_revision, &target, false).is_some());
    assert!(write(&store, "autre", &target, false).is_some());

    assert_eq!(
        write(&store, &revision, &answer, true),
        Some(ExportError::File(files::Error::OriginalDestination))
    );
    assert_eq!(fs::read(&answer).unwrap(), written);

    fs::write(&target, b"ancien").unwrap();
    assert_eq!(
        write(&store, &revision, &target, false),
        Some(ExportError::DestinationOccupied)
    );
    assert_eq!(fs::read(&target).unwrap(), b"ancien");
    assert_eq!(write(&store, &revision, &target, true), None);
    assert!(read(&target).contains("Bastin"));

    // A newer revision of the dossier.
    let path = temp.path().join("autre.txt");
    fs::write(&path, "Mme Zyrelle Vorzan signe.\n").unwrap();
    let mut engine = Injected(&[("Zyrelle Vorzan", "person", "person")], None);
    let next = store
        .txt_inspection(&case, &revision)
        .unwrap()
        .inspect_loaded_names(text_input(&path), &mut engine)
        .unwrap();
    export(&mut store, next, &temp.path().join("autre.anon.txt"));
    let late = temp.path().join("tard.docx");
    assert!(write(&store, &revision, &late, false).is_some());

    let head = store.case(&case).unwrap().active_revision;
    let draft = store.inspect_word_restore(&case, &head, &answer).unwrap();
    fs::write(&answer, docx(&paragraph("Autre."))).unwrap();
    assert_eq!(
        store
            .write_word_restore(&draft, &head, &late, &none, false)
            .err(),
        Some(ExportError::SourceChanged)
    );
    assert!(!late.exists());
}

#[test]
fn a_date_alone_does_not_say_a_document_holds_replacements() {
    let temp = tempfile::tempdir().unwrap();
    let (mut store, case, _) = dossier(temp.path());
    let born = pseudonym(&mut store, &case, BORN);
    let surname = pseudonym(&mut store, &case, "Bastin");
    let path = temp.path().join("autre.docx");
    let holds = |body: String| {
        fs::write(&path, docx(&body)).unwrap();
        store.holds_pseudonyms(&case, &path).unwrap()
    };
    assert!(!holds(paragraph(&format!("Audience du {born}."))));
    assert!(!holds(
        paragraph(&format!("Le {born}.")) + &paragraph(&format!("Soit le {}.", in_figures(&born)))
    ));
    assert!(holds(paragraph(&format!("{surname}, le {born}."))));
}
