//! What a Word document says over two paragraphs or two cells is read as over
//! two lines. Every document and value is invented.
use super::*;

struct Case {
    temp: tempfile::TempDir,
    store: Store,
    id: String,
    /// The last copy saved.
    saved: String,
}

impl Case {
    fn new() -> Self {
        let temp = tempfile::tempdir().unwrap();
        let mut store = open(&temp.path().join("cases.db"));
        let id = store.create_case("synthetique").unwrap().id;
        Case {
            temp,
            store,
            id,
            saved: String::new(),
        }
    }

    fn draft(&mut self, body: &str) -> TxtDraft {
        let path = self.temp.path().join("piece.docx");
        fs::write(&path, docx(body)).unwrap();
        let expected = self.store.case(&self.id).unwrap().active_revision;
        let mut engine = Injected(&[], None);
        self.store
            .txt_inspection(&self.id, &expected)
            .unwrap()
            .inspect_loaded_names(input(&path), &mut engine)
            .unwrap()
    }

    fn target(&self) -> std::path::PathBuf {
        self.temp.path().join("piece.anon.md")
    }

    /// The questions, and the copy under the answers a user gets by default.
    fn copy(&mut self, body: &str) -> (Vec<String>, Result<String, ExportError>) {
        let draft = self.draft(body);
        let asked = asked(&self.store, &draft, &[]);
        let target = self.target();
        let written = self.save(draft, &[], None, &target);
        (asked, written)
    }

    fn save(
        &mut self,
        mut draft: TxtDraft,
        actions: &[NameAction],
        answers: Option<Vec<ReviewDecision>>,
        target: &Path,
    ) -> Result<String, ExportError> {
        let (case, revision) = (draft.case_id.clone(), draft.revision_id.clone());
        let answers = match answers {
            Some(answers) => answers,
            None => defaults(&self.store, &draft, actions),
        };
        let prepared = self
            .store
            .prepare_names_actions(&draft, actions, &answers)?;
        let basis = anonym_core::txt::ReviewBasis::capture_names(draft.report()).unwrap();
        draft
            .record_review(basis, zeroize::Zeroizing::new("edits".into()))
            .unwrap();
        *draft.report_mut() = prepared;
        self.store.preview_txt(&case, &revision, &mut draft)?;
        if target.exists() {
            draft.confirm_replacement(target).unwrap();
        }
        let record = self
            .store
            .export_ocr_markdown(&case, &revision, draft, target)?;
        self.saved = record.id;
        Ok(fs::read_to_string(target).unwrap())
    }
}

fn asked(store: &Store, draft: &TxtDraft, actions: &[NameAction]) -> Vec<String> {
    let review = store.names_review(draft, actions).unwrap();
    review
        .standard
        .identifier_reviews()
        .iter()
        .map(|d| draft.text()[d.span().start..d.span().end].to_owned())
        .collect()
}

fn defaults(store: &Store, draft: &TxtDraft, actions: &[NameAction]) -> Vec<ReviewDecision> {
    let review = store.names_review(draft, actions).unwrap();
    review
        .standard
        .identifier_reviews()
        .iter()
        .map(|item| match item.category() {
            Category::Person | Category::Organization => ReviewDecision::Mask,
            _ => ReviewDecision::Substitute,
        })
        .collect()
}

fn paragraphs(texts: &[&str]) -> String {
    texts.iter().map(|t| paragraph(t)).collect()
}

fn table(rows: &[&[&str]]) -> String {
    let rows: String = rows
        .iter()
        .map(|cells| {
            let cells: String = cells
                .iter()
                .map(|c| format!("<w:tc>{}</w:tc>", paragraph(c)))
                .collect();
            format!("<w:tr>{cells}</w:tr>")
        })
        .collect();
    format!("<w:tbl>{rows}</w:tbl>")
}

#[test]
fn a_value_in_the_cell_after_its_label_is_hidden() {
    for (label, value) in [
        ("SIRET", "732 829 320 00074"),
        ("SIREN", "732 829 320"),
        ("Matricule", "A48213"),
        ("Matricule :", "48213"),
        ("Date de naissance", "03/03/1980"),
        ("Né(e) le", "3 mars 1980"),
        ("RG n°", "24/01234"),
    ] {
        for body in [table(&[&[label, value]]), paragraphs(&[label, value])] {
            let mut case = Case::new();
            let (_, copy) = case.copy(&body);
            let copy = copy.unwrap_or_else(|e| panic!("{label}: {e:?}"));
            assert!(
                copy.contains(label) && !copy.contains(value),
                "{label}: {copy}"
            );
        }
    }
}

#[test]
fn an_employee_number_under_its_bare_label_is_asked_and_hidden_by_default() {
    let body = table(&[&["Matricule", "48213"], &["Emploi", "Comptable"]]);
    let mut case = Case::new();
    let draft = case.draft(&body);
    let review = case.store.names_review(&draft, &[]).unwrap();
    assert_eq!(asked(&case.store, &draft, &[]), ["48213"]);
    let flags = serde_json::to_value(&review.plan.pending[0]).unwrap();
    assert_eq!(flags["canReclassifyIdentity"], true, "{flags}");
    assert_eq!(flags["canKeepInClear"], true, "{flags}");
    let target = case.target();
    let hidden = case.save(draft, &[], None, &target).unwrap();
    assert!(!hidden.contains("48213"), "{hidden}");
}

#[test]
fn the_lines_under_a_street_are_read_paragraph_by_paragraph() {
    let mut case = Case::new();
    let (_, copy) = case.copy(&paragraphs(&[
        "Adresse : 17 rue des Tilleuls",
        "Résidence Beau Site",
        "Le Moulin",
        "BP 3153",
        "74200 VORNELLES",
        "Objet : mise en demeure",
    ]));
    let copy = copy.unwrap();
    for hidden in ["Beau Site", "Moulin", "3153", "74200", "VORNELLES"] {
        assert!(!copy.contains(hidden), "{hidden}: {copy}");
    }
    assert!(copy.contains("Objet : mise en demeure"), "{copy}");
}

#[test]
fn a_company_announced_by_the_paragraph_above_is_hidden() {
    let mut case = Case::new();
    let (_, copy) = case.copy(&paragraphs(&[
        "M. Paul Vernet, gérant de la société",
        "Zarvil Conseil, atteste avoir payé.",
    ]));
    let copy = copy.unwrap();
    assert!(!copy.contains("Zarvil"), "{copy}");

    // A title is no company.
    let mut case = Case::new();
    let (asked, copy) = case.copy(&paragraphs(&[
        "Mme Zyrelle Vorzan représente la société",
        "ARTICLE 1",
        "Les parties conviennent.",
    ]));
    let copy = copy.unwrap();
    assert!(copy.contains("ARTICLE 1"), "{asked:?} {copy}");
}

/// A number cut by a paragraph is not read as one, and nothing added runs from
/// one passage into the next.
#[test]
fn a_paragraph_does_not_end_a_line() {
    let mut case = Case::new();
    let (_, copy) = case.copy(&paragraphs(&["Le contrat 01 99 00", "04 76 est signé."]));
    assert_eq!(copy.err(), Some(ExportError::NoSubstitutions));
    for (lines, kept) in [
        (
            ["Mandataire : Élisa Brumécaille", "Domiciliation : Lyon"],
            "Domiciliation : ",
        ),
        (["Me Paul Vernet-", "Dupré, avocat"], ", avocat"),
    ] {
        let mut case = Case::new();
        let (_, copy) = case.copy(&paragraphs(&lines));
        let copy = copy.unwrap();
        assert!(copy.contains(kept), "{copy}");
    }
}

/// The same words without passages are read as before: by line only.
#[test]
fn a_text_file_is_read_as_before() {
    let case = Case::new();
    let path = case.temp.path().join("piece.txt");
    fs::write(&path, "SIRET\n\n732 829 320 00074\n\nRG n°\n\n24/01234\n").unwrap();
    let expected = case.store.case(&case.id).unwrap().active_revision;
    let mut engine = Injected(&[], None);
    let mut draft = case
        .store
        .txt_inspection(&case.id, &expected)
        .unwrap()
        .inspect_loaded_names(input(&path), &mut engine)
        .unwrap();
    assert!(asked(&case.store, &draft, &[]).is_empty());
    let report = case.store.prepare_names_actions(&draft, &[], &[]).unwrap();
    *draft.report_mut() = report;
    let preview = case.store.preview_txt(&case.id, &expected, &mut draft);
    assert_eq!(preview.err(), Some(ExportError::NoSubstitutions));
}

/// The category of a question changed, another left in clear, a line under a
/// street kept, and one company written two ways: saved, then corrected.
#[test]
fn a_word_review_is_changed_saved_and_reopened() {
    let body = table(&[&["Matricule", "48213"], &["Matricule", "77120"]])
        + &paragraphs(&[
            "Employeur : SARL Zarvil Conseil",
            "La SARL ZARVIL  CONSEIL atteste avoir payé.",
            "Adresse : 17 rue des Tilleuls",
            "Le Moulin",
            "74200 VORNELLES",
        ]);
    let mut case = Case::new();
    let draft = case.draft(&body);
    let start = draft.text().find("Le Moulin").unwrap();
    let keep = [NameAction::KeepValue {
        start,
        end: start + "Le Moulin".len(),
    }];
    let questions = asked(&case.store, &draft, &keep);
    let answers: Vec<_> = questions
        .iter()
        .zip(defaults(&case.store, &draft, &keep))
        .map(|(value, default)| match value.as_str() {
            "48213" => ReviewDecision::ReclassifyIdentity {
                category: Category::Organization,
            },
            "77120" => ReviewDecision::Keep,
            _ => default,
        })
        .collect();
    assert!(questions.contains(&"48213".to_owned()), "{questions:?}");
    assert!(questions.contains(&"77120".to_owned()), "{questions:?}");
    let target = case.target();
    let copy = case
        .save(draft, &keep, Some(answers.clone()), &target)
        .unwrap();
    assert!(!copy.contains("48213") && copy.contains("77120"), "{copy}");
    assert!(copy.contains("Le Moulin"), "{copy}");
    assert!(
        !copy.contains("VORNELLES") && !copy.to_lowercase().contains("zarvil"),
        "{copy}"
    );
    // One company, one pseudonym, however it is written.
    let company = copy
        .split("SARL ")
        .skip(1)
        .map(|rest| rest.split_whitespace().next().unwrap().to_lowercase())
        .collect::<Vec<_>>();
    assert_eq!(company.len(), 2, "{copy}");
    assert_eq!(company[0], company[1], "{copy}");

    let active = case.store.case(&case.id).unwrap().active_revision;
    let id = case.saved.clone();
    let (again, _, _) = case.store.reopen_review(&case.id, &active, &id).unwrap();
    assert_eq!(asked(&case.store, &again, &keep), questions);
    let corrected = case.save(again, &keep, Some(answers), &target).unwrap();
    assert_eq!(corrected, copy);
}

/// A value only the second reading finds, left by the user, stays listed as
/// left by them: that is what lets them take it back.
#[test]
fn a_value_of_the_second_reading_left_by_the_user_is_listed_as_such() {
    let body = paragraphs(&["Né le", "3 mars 1980 à Vornelles"]);
    let mut case = Case::new();
    let draft = case.draft(&body);
    let start = draft.text().find("3 mars 1980").unwrap();
    let keep = [NameAction::KeepValue {
        start,
        end: start + "3 mars 1980".len(),
    }];
    let review = case.store.names_review(&draft, &keep).unwrap();
    let map = serde_json::to_value(&review.map).unwrap();
    let kept = &map["kept"][0];
    assert_eq!(kept["original"], "3 mars 1980", "{map}");
    // Its kind is what the review shows it under.
    assert_eq!(kept["kind"], "birth_date", "{map}");
}

/// One value the model proposed under one label, or nothing.
type Proposal = &'static [(&'static str, &'static str, &'static str)];

fn proposed(value: &'static str, label: &'static str) -> Proposal {
    Box::leak(Box::new([(value, label, "")]))
}

impl Case {
    fn draft_with(&mut self, body: &str, model: Proposal) -> TxtDraft {
        let path = self.temp.path().join("piece.docx");
        fs::write(&path, docx(body)).unwrap();
        let expected = self.store.case(&self.id).unwrap().active_revision;
        let mut engine = Injected(model, None);
        self.store
            .txt_inspection(&self.id, &expected)
            .unwrap()
            .inspect_loaded_names(input(&path), &mut engine)
            .unwrap()
    }
}

/// The copy under the default answers; a copy with nothing replaced is the text.
fn readable(body: &str, value: &'static str, label: Option<&'static str>) -> bool {
    let model = label.map_or(&[][..], |label| proposed(value, label));
    let mut case = Case::new();
    let draft = case.draft_with(body, model);
    let target = case.target();
    match case.save(draft, &[], None, &target) {
        Ok(copy) => copy.contains(value),
        Err(ExportError::NoSubstitutions) => true,
        Err(e) => panic!("{value} {label:?}: {e:?}"),
    }
}

const DATE_LABELS: [&str; 3] = ["date_of_birth", "date", "date_time"];

#[test]
fn a_birth_date_the_model_proposes_is_replaced() {
    let date = "12/05/1984";
    for body in [
        table(&[&["Date de naissance", date]]),
        paragraphs(&["Date de naissance", date]),
    ] {
        for label in [None].into_iter().chain(DATE_LABELS.map(Some)) {
            assert!(!readable(&body, date, label), "{label:?} {body}");
        }
    }
    for body in [
        table(&[&["Date d'embauche", date]]),
        paragraphs(&["Date d'embauche", date]),
    ] {
        for label in [None].into_iter().chain(DATE_LABELS.map(Some)) {
            assert!(readable(&body, date, label), "{label:?} {body}");
        }
    }
}

#[test]
fn a_birth_date_left_by_the_user_stays_and_stays_theirs() {
    let date = "12/05/1984";
    let bodies = [
        table(&[
            &["Date de naissance", date],
            &["SIRET", "732 829 320 00074"],
        ]),
        paragraphs(&["Date de naissance", date, "SIRET", "732 829 320 00074"]),
    ];
    for body in &bodies {
        for label in [None].into_iter().chain(DATE_LABELS.map(Some)) {
            let model = label.map_or(&[][..], |label| proposed(date, label));
            let mut case = Case::new();
            let draft = case.draft_with(body, model);
            let start = draft.text().find(date).unwrap();
            let keep = [NameAction::KeepValue {
                start,
                end: start + date.len(),
            }];
            let listed = |store: &Store, draft: &TxtDraft| {
                let review = store.names_review(draft, &keep).unwrap();
                let map = serde_json::to_value(&review.map).unwrap();
                let rows: Vec<_> = map["kept"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .filter(|row| row["original"] == date)
                    .map(|row| (row["reason"].clone(), row["kind"].clone()))
                    .collect();
                assert_eq!(rows.len(), 1, "{label:?} {map}");
                assert_eq!(rows[0].0, "user_kept", "{label:?} {map}");
                assert_eq!(rows[0].1, "birth_date", "{label:?} {map}");
            };
            listed(&case.store, &draft);
            let target = case.target();
            let copy = case.save(draft, &keep, None, &target).unwrap();
            assert!(copy.contains(date), "{label:?}: {copy}");

            let active = case.store.case(&case.id).unwrap().active_revision;
            let id = case.saved.clone();
            let (again, _, _) = case.store.reopen_review(&case.id, &active, &id).unwrap();
            listed(&case.store, &again);
            let corrected = case.save(again, &keep, None, &target).unwrap();
            assert_eq!(corrected, copy, "{label:?}");
        }
    }
}

/// What the second reading hides stays hidden when the model proposed it and
/// the first reading would have left it for a reason of its own.
#[test]
fn an_automatic_reason_does_not_keep_what_the_second_reading_hides() {
    for (lines, value, label) in [
        (
            ["Matricule", "3919", "Emploi : cadre"],
            "3919",
            "phone_number",
        ),
        // A date certified as left in clear, hidden as a number: no refusal.
        (
            ["Matricule", "12/05/1984", "Emploi : cadre"],
            "12/05/1984",
            "date",
        ),
        (
            ["Adresse : 17 rue des Tilleuls", "Europe", "74200 VORNELLES"],
            "Europe",
            "city",
        ),
        (
            [
                "Adresse : 17 rue des Tilleuls",
                "les jardins",
                "74200 VORNELLES",
            ],
            "les jardins",
            "city",
        ),
    ] {
        let body = paragraphs(&lines);
        assert!(!readable(&body, value, None), "{value}");
        assert!(!readable(&body, value, Some(label)), "{value} {label}");
    }
}

/// A proposal of the model never makes readable what is hidden without it.
#[test]
fn a_proposal_never_makes_a_hidden_value_readable() {
    let documents: &[(&[&str], &str)] = &[
        (&["SIRET", "732 829 320 00074"], "732 829 320 00074"),
        (&["SIREN", "732 829 320"], "732 829 320"),
        (&["Matricule", "A48213"], "A48213"),
        (&["Matricule :", "48213"], "48213"),
        (&["Matricule", "3919"], "3919"),
        (&["Date de naissance", "03/03/1980"], "03/03/1980"),
        (&["Né(e) le", "3 mars 1980"], "3 mars 1980"),
        (&["Né le", "3 mars 1980 à Vornelles"], "Vornelles"),
        (&["RG n°", "24/01234"], "24/01234"),
        (
            &[
                "Adresse : 17 rue des Tilleuls",
                "Le Moulin",
                "74200 VORNELLES",
            ],
            "Le Moulin",
        ),
        (
            &["Adresse : 17 rue des Tilleuls", "Europe", "74200 VORNELLES"],
            "Europe",
        ),
        (
            &[
                "Adresse : 17 rue des Tilleuls",
                "BP 3153",
                "74200 VORNELLES",
            ],
            "3153",
        ),
        (
            &[
                "M. Paul Vernet, gérant de la société",
                "Zarvil Conseil, atteste.",
            ],
            "Zarvil Conseil",
        ),
    ];
    let labels = [
        "date_of_birth",
        "date",
        "date_time",
        "city",
        "location",
        "country",
        "address",
        "postal_code",
        "phone_number",
        "organization_name",
        "employee_id",
        "account_number",
    ];
    let mut shown = Vec::new();
    for &(lines, value) in documents {
        let cells: Vec<&[&str]> = vec![lines];
        for body in [paragraphs(lines), table(&cells)] {
            if readable(&body, value, None) {
                continue;
            }
            for label in labels {
                if readable(&body, value, Some(label)) {
                    shown.push((value, label));
                }
            }
        }
    }
    assert!(shown.is_empty(), "{shown:?}");
}
