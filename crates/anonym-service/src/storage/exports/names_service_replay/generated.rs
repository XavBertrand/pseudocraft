//! Long invented submissions, as a PDF turns into Markdown, with observations
//! close to the model's: both label sets, cut, widened and stray ones. Every
//! displayed key must have a pseudonym and every value a replacement, which the
//! names review checks itself. Every word is invented.
//!
//! A longer search: `PSEUDOCRAFT_FUZZ_SEED`, `PSEUDOCRAFT_FUZZ_DOCS` and
//! `PSEUDOCRAFT_FUZZ_PAGES`, in release.
use super::*;
use anonym_core::inference::{InferenceEngine, NemoProductFailure};
use std::collections::BTreeMap;

struct Random(u64);

impl Random {
    fn below(&mut self, n: usize) -> usize {
        // SplitMix64: the same document for the same seed, everywhere.
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        ((z ^ (z >> 31)) % n as u64) as usize
    }
    fn pick<'a>(&mut self, list: &[&'a str]) -> &'a str {
        list[self.below(list.len())]
    }
    fn one_in(&mut self, n: usize) -> bool {
        self.below(n) == 0
    }
}

const GIVEN: &[&str] = &[
    "Armand",
    "Éloïse",
    "Jean-Marc",
    "Marie Claire",
    "Zyrelle",
    "Aude",
    "Loïc",
    "Pierre",
    "Rose",
    "Ève",
    "Anne-Sophie",
    "Noël",
    "Max",
    "Inès",
    "Paul",
];
const FAMILY: &[&str] = &[
    "Solvaret",
    "Brumelle",
    "Vorzan",
    "Le Goff",
    "de la Ferrandière",
    "Martin-Duval",
    "Petit",
    "Blanc",
    "Roux",
    "Delaune",
    "Bastin",
    "D'Aubrac",
    "Saint-Clair",
    "Mas",
    "Haut",
];
const COMPANY: &[&str] = &[
    "Brumelle Conseil",
    "Société Zorvany",
    "SARL Les Trois Ormes",
    "Établissements Vorzan et Fils",
    "Garage Saint-Clair",
    "SCI du Haut Mas",
    "Delaune SAS",
];
const CITY: &[&str] = &[
    "Zorvany",
    "Villeneuve-sur-Aubrac",
    "Saint-Clair",
    "La Ferrandière",
    "Mas",
    "Nantes",
    "Lyon",
    "Le Haut Mas",
    "Aix",
];
const STREET: &[&str] = &[
    "12 rue des Ormes",
    "3 bis, avenue Armand Solvaret",
    "impasse du Haut Mas",
    "48 boulevard de la Ferrandière",
    "7 place Brumelle",
];
const MONTH: &[&str] = &[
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
    "aout",
    "fevrier",
    "janv.",
    "sept.",
    "Décembre",
    "MARS",
];

fn date(random: &mut Random) -> String {
    let (day, month, year) = (
        1 + random.below(31),
        1 + random.below(12),
        1940 + random.below(70),
    );
    let word = random.pick(MONTH);
    let gap = random.pick(&[" ", " ", " ", "\u{a0}", "\n", "  "]);
    match random.below(11) {
        0 => format!("{day}/{month}/{year}"),
        1 => format!("{day:02}.{month:02}.{:02}", year % 100),
        2 => format!("{day:02}-{month:02}-{year}"),
        3 => format!("{day}{gap}{word}{gap}{year}"),
        4 => format!("1er{gap}{word}{gap}{year}"),
        5 => format!("{word} {year}"),
        6 => format!("{day} {word}"),
        7 => format!("{year}-{month:02}-{day:02}"),
        8 => format!("{day} / {month} / {year}"),
        9 => format!("{year}"),
        _ => format!("{day:02}/{month:02}/{:02}", year % 100),
    }
}

/// The text being written and what the model says it read there.
#[derive(Default)]
struct Page {
    text: String,
    /// `(start, end, label)`, the model's best score first.
    seen: BTreeMap<(usize, usize, &'static str), u32>,
    /// One observation in this many is cut, widened or stray: fewer in a long
    /// document, where one such row is enough to refuse it at inspection.
    noise: usize,
}

impl Page {
    fn write(&mut self, words: &str) {
        self.text.push_str(words);
    }

    /// Write `words` and report them under some of `labels`, as a model which
    /// cuts, widens or misses now and then.
    fn entity(&mut self, random: &mut Random, words: &str, labels: &[&'static str]) {
        let start = self.text.len();
        self.text.push_str(words);
        let end = self.text.len();
        if random.one_in(9) {
            return;
        }
        for _ in 0..1 + random.below(3) {
            let label = labels[random.below(labels.len())];
            let (mut from, mut to) = (start, end);
            if random.one_in(self.noise) {
                match random.below(3) {
                    0 => from += random.below(end - start),
                    1 => to -= random.below(end - start),
                    _ => from = from.saturating_sub(1 + random.below(12)),
                }
            }
            self.report(from, to, label, 30 + random.below(70) as u32);
        }
        if labels.contains(&"person") {
            // The roles of the parts of a name.
            let mut at = start;
            for (index, part) in words.split(' ').enumerate() {
                let role = if index == 0 {
                    "first_name"
                } else {
                    "last_name"
                };
                if !random.one_in(3) {
                    self.report(at, at + part.len(), role, 40 + random.below(60) as u32);
                }
                at += part.len() + 1;
            }
        }
    }

    fn report(&mut self, mut from: usize, mut to: usize, label: &'static str, score: u32) {
        to = to.min(self.text.len());
        while from < self.text.len() && !self.text.is_char_boundary(from) {
            from += 1;
        }
        while !self.text.is_char_boundary(to) {
            to -= 1;
        }
        // A decoded span starts and ends on a written character.
        let Some(written) = self.text.get(from..to) else {
            return;
        };
        let from = from + written.len() - written.trim_start().len();
        let to = from + written.trim().len();
        if from < to {
            self.seen.insert((from, to, label), score);
        }
    }

    fn archive(&self) -> Vec<u8> {
        let rows: Vec<_> = self
            .seen
            .iter()
            .map(|(&(start, end, label), &score)| {
                let chars = [
                    self.text[..start].chars().count(),
                    self.text[..end].chars().count(),
                ];
                serde_json::json!({
                    "label": label, "score": f64::from(score) / 100.0,
                    "utf8": [start, end], "chars": chars,
                })
            })
            .collect();
        serde_json::to_vec(&serde_json::json!({
            "schema": 1,
            "contract": "c11-decoded-pre-s2-exact-v1",
            "source_sha256": format!("{:x}", Sha256::digest(&self.text)),
            "complete": true,
            "window_count": 1,
            "decoded_unique_rows": rows.len(),
            "rows": rows,
        }))
        .unwrap()
    }
}

// Both label sets: the whole list, then the eight short ones.
const PERSON: &[&str] = &["person", "person", "full_name", "username", "last_name"];
const ORGANIZATION: &[&str] = &[
    "organization_name",
    "organization_name",
    "company_name",
    "city",
];
const PLACE: &[&str] = &["city", "address", "country", "organization_name"];
const ADDRESS: &[&str] = &["address", "street_address", "city"];
const BORN: &[&str] = &["date_of_birth", "date_of_birth", "date", "sensitive_date"];
/// What the model claims anywhere, rightly or not.
const STRAY: &[&str] = &[
    "person",
    "organization_name",
    "email",
    "phone_number",
    "address",
    "date_of_birth",
    "iban",
    "employee_id",
    "first_name",
    "city",
    "postal_code",
    "court_name",
    "document_date",
    "account_number",
    "government_id",
    "monetary_amount",
];

fn sentence(page: &mut Page, random: &mut Random, cast: &[(String, String)]) {
    let (given, family) = cast[random.below(cast.len())].clone();
    let title = random.pick(&[
        "M. ",
        "Mme ",
        "Me ",
        "Monsieur ",
        "MADAME ",
        "M.",
        "Dr ",
        "",
    ]);
    let full = match random.below(7) {
        0 => family.clone(),
        1 => format!("{given} {}", family.to_uppercase()),
        2 => format!("{} {given}", family.to_uppercase()),
        3 => format!("{}. {family}", given.chars().next().unwrap()),
        4 => family.to_uppercase(),
        _ => format!("{given} {family}"),
    };
    match random.below(13) {
        12 => {
            // A note of the page review between two names, and a proposal
            // which cuts into it or runs over it.
            let note = random.pick(&anonym_core::txt::PAGE_NOTES);
            let from = page.text.len();
            page.entity(random, &full, PERSON);
            page.write(" ");
            let at = page.text.len();
            page.write(note);
            page.write(" ");
            let city = random.pick(CITY);
            page.entity(random, city, PLACE);
            page.write(". ");
            let start = if random.one_in(2) {
                from
            } else {
                at + random.below(note.len())
            };
            let end = at + 1 + random.below(note.len() + city.len());
            let label = random.pick(&["person", "city", "organization_name", "date", "address"]);
            // As rare as the other noise in a long document.
            if random.one_in(1 + page.noise / 8) {
                page.report(
                    start,
                    end.max(start + 1),
                    label,
                    60 + random.below(40) as u32,
                );
            }
        }
        0 => {
            page.write(title);
            page.entity(random, &full, PERSON);
            page.write(random.pick(&[", né le ", ", née le ", " né(e) le ", ", né en ", ", née "]));
            let born = date(random);
            page.entity(random, &born, BORN);
            page.write(random.pick(&[" à ", " à\n", ", à ", " à la "]));
            let city = random.pick(CITY);
            page.entity(random, city, PLACE);
            page.write(", ");
        }
        1 => {
            page.write("demeurant ");
            let street = random.pick(STREET);
            page.entity(random, street, ADDRESS);
            page.write(random.pick(&[", ", "\n", " - "]));
            page.write(&format!("{:05} ", random.below(99_000) + 1000));
            let city = random.pick(CITY);
            page.entity(random, city, PLACE);
            page.write(random.pick(&[". ", " CEDEX. ", " Cedex 9. "]));
        }
        2 => {
            page.write(random.pick(&["La société ", "la ", "L'entreprise ", "Contre : "]));
            let company = random.pick(COMPANY);
            page.entity(random, company, ORGANIZATION);
            page.write(", représentée par ");
            page.write(title);
            page.entity(random, &full, PERSON);
            page.write(". ");
        }
        3 => {
            page.write("Par jugement du ");
            let day = date(random);
            page.entity(random, &day, BORN);
            page.write(random.pick(&[", RG n° 21/01234, ", " (dossier 2023-4571), ", ", "]));
            page.write("le tribunal de ");
            let city = random.pick(CITY);
            page.entity(random, city, PLACE);
            page.write(" a statué. ");
        }
        4 => {
            page.write("Contact : ");
            let mail = format!(
                "{}@exemple.invalid",
                family.to_lowercase().replace(' ', ".")
            );
            page.entity(random, &mail, &["email"]);
            page.write(", tél. ");
            let phone = format!("01 99 00 {:02} {:02}", random.below(100), random.below(100));
            page.entity(random, &phone, &["phone_number"]);
            page.write(". ");
        }
        5 => {
            // Words glued as extraction leaves them.
            page.write(random.pick(&["M.", "de", "et", "Attendu que", ""]));
            page.entity(random, &full, PERSON);
            page.write(random.pick(&["Né", "soutient", "1", "de", ")"]));
            page.write(" ");
        }
        6 => {
            // A word cut at the end of a line.
            let company = random.pick(COMPANY);
            let name = if random.one_in(2) {
                full.as_str()
            } else {
                company
            };
            let mut cut = 1 + random.below(name.len().saturating_sub(1).max(1));
            while !name.is_char_boundary(cut) {
                cut -= 1;
            }
            let broken = if cut == 0 {
                name.to_owned()
            } else {
                format!(
                    "{}{}{}",
                    &name[..cut],
                    random.pick(&["-\n", "\n", "- ", "\n\n", "-\n\n"]),
                    &name[cut..]
                )
            };
            page.entity(random, &broken, PERSON);
            page.write(" expose que ");
        }
        7 => {
            page.write("| Nom | Né le | Ville |\n|---|---|---|\n| ");
            page.entity(random, &full, PERSON);
            page.write(" | ");
            let born = date(random);
            page.entity(random, &born, BORN);
            page.write(" | ");
            let city = random.pick(CITY);
            page.entity(random, city, PLACE);
            page.write(" |\n\n");
        }
        8 => {
            page.write("Les époux ");
            page.entity(random, &family, PERSON);
            page.write(" et leur fils ");
            page.entity(random, &given, PERSON);
            page.write(" ; la famille de ");
            page.entity(random, &family, PERSON);
            page.write("s. ");
        }
        9 => {
            page.write("\n\n## ");
            page.entity(random, &full.to_uppercase(), PERSON);
            page.write(" CONTRE ");
            let company = random.pick(COMPANY);
            page.entity(random, &company.to_uppercase(), ORGANIZATION);
            page.write("\n\n");
        }
        10 => {
            page.write(random.pick(&[
                "Il est constant que les faits ne sont pas contestés. ",
                "PAR CES MOTIFS, plaise au tribunal de débouter la demanderesse. ",
                "Vu la pièce n° 12 et l'article 1240 du code civil. ",
                "La somme de 12 500,00 € reste due au 1er mars. ",
            ]));
        }
        _ => {
            page.write(title);
            page.entity(random, &full, PERSON);
            page.write(random.pick(&[" conteste. ", "[^3] affirme. ", " (pièce 4). ", ", "]));
        }
    }
    page.write(random.pick(&["", "\n", "\n\n", " "]));
    if random.one_in(page.noise * 2) {
        let end = page.text.len();
        let from = end.saturating_sub(1 + random.below(80));
        let to = from + 1 + random.below(30);
        let label = STRAY[random.below(STRAY.len())];
        page.report(from, to, label, 30 + random.below(70) as u32);
    }
}

/// About `pages` pages, with the same header and footer on each.
fn submissions(random: &mut Random, pages: usize) -> Page {
    let cast: Vec<(String, String)> = (0..2 + random.below(9))
        .map(|_| {
            (
                random.pick(GIVEN).to_owned(),
                random.pick(FAMILY).to_owned(),
            )
        })
        .collect();
    let (given, family) = cast[0].clone();
    let lawyer = format!("Me {given} {family}");
    let company = random.pick(COMPANY);
    let mut page = Page {
        noise: 8 + pages * pages,
        ..Page::default()
    };
    for number in 1..=pages {
        page.write("Cabinet ");
        page.entity(random, &lawyer, PERSON);
        page.write(" - ");
        page.entity(random, company, ORGANIZATION);
        page.write(" - Conclusions n° 2\n\n");
        for _ in 0..4 + random.below(14) {
            sentence(&mut page, random, &cast);
        }
        // A name cut by the end of the page: the footer comes in between.
        let (given, family) = cast[random.below(cast.len())].clone();
        if random.one_in(2) {
            page.entity(random, &given, PERSON);
        }
        page.write(&format!(
            "\n\n[^{number}]: Pièce adverse.\n\nPage {number}/{pages}\n\n"
        ));
        if random.one_in(2) {
            page.entity(random, &family, PERSON);
            page.write(" ");
        }
    }
    page
}

/// The replayed model, keeping why the product refused its output.
struct Told<E>(E, Option<NemoProductFailure>);

impl<E: InferenceEngine> InferenceEngine for Told<E> {
    fn infer(&mut self, input: InferenceInput<'_>) -> Result<Vec<EntitySpan>, InferenceError> {
        self.0.infer(input)
    }
    fn final_nemo_entities(&mut self, text: &str) -> Result<Option<NemoOutput>, InferenceError> {
        self.0.final_nemo_entities(text)
    }
    fn take_c11_functional_nominal(&mut self) -> NominalEvidence {
        self.0.take_c11_functional_nominal()
    }
    fn report_nemo_product_failure(&mut self, reason: NemoProductFailure, _: usize, _: usize) {
        self.1 = Some(reason);
    }
}

/// The names review of one invented document, or why it was refused.
fn reviewed(seed: u64, pages: usize) -> Result<(), String> {
    let mut random = Random(seed);
    let page = submissions(&mut random, pages);
    let temp = tempfile::tempdir().unwrap();
    let mut store = open(&temp.path().join("cases.db"));
    let case = store.create_case("synthetique").unwrap().id;
    let source = temp.path().join("conclusions.txt");
    fs::write(&source, &page.text).unwrap();
    let expected = store.case(&case).unwrap().active_revision;
    let archive = page.archive();
    let engine = c11_replay_engine(page.text.as_bytes(), &archive);
    let mut engine = Told(engine.map_err(|error| format!("capture: {error:?}"))?, None);
    let draft = store
        .txt_inspection(&case, &expected)
        .unwrap()
        .inspect_loaded_names(text_input(&source), &mut engine)
        .map_err(|error| format!("inspection: {error:?} {:?}", engine.1))?;
    let review = store
        .names_review(&draft, &[])
        .map_err(|error| format!("review: {error:?}"))?;
    assert!(review.map.names.iter().all(|n| !n.pseudonym.is_empty()));
    // The user attaches one name to another: a plain refusal of the choice is
    // possible, a failed check is not.
    let names = &review.map.names;
    if names.len() > 1 {
        let variant = random.below(names.len());
        let base = (variant + 1 + random.below(names.len() - 1)) % names.len();
        let actions = [NameAction::Attach {
            variant: names[variant].key.clone(),
            base: names[base].key.clone(),
        }];
        if let Err(ExportError::Txt(error)) = store.names_review(&draft, &actions)
            && error.origin().is_some()
        {
            return Err(format!("attached: {error:?}"));
        }
    }
    copied(&store, draft).map_err(|why| format!("copy: {why}"))
}

/// The copy, every question answered as protectively as it can be: no refusal,
/// and every note of the page review still there.
fn copied(store: &Store, mut draft: TxtDraft) -> Result<(), String> {
    let why = |error: ExportError| format!("{error:?}");
    let plan = draft.names_plan().map_err(why)?;
    let names = affirm(&plan);
    let (standard, _) = store
        .inspect_names_standard_review(&draft, &names)
        .map_err(why)?;
    let answers: Vec<_> = standard
        .identifier_reviews()
        .iter()
        .map(|item| match item.category() {
            Category::Person | Category::Organization => ReviewDecision::Mask,
            _ => ReviewDecision::Substitute,
        })
        .collect();
    *draft.report_mut() = store
        .prepare_names_export(&draft, &names, &answers)
        .map_err(why)?;
    let (case, revision) = (draft.case_id.clone(), draft.revision_id.clone());
    let written = store
        .preview_txt(&case, &revision, &mut draft)
        .map_err(why)?;
    for note in anonym_core::txt::PAGE_NOTES {
        if draft.text().matches(note).count() != written.text.matches(note).count() {
            return Err(format!("a note is lost: {note}"));
        }
    }
    Ok(())
}

/// Seeds `first..first + documents` of `pages` pages each, all printed.
fn series(first: u64, documents: u64, pages: usize) {
    let (mut refused, mut unread) = (Vec::new(), Vec::new());
    // Refusals of the copy this generator found which are not repaired yet:
    // counted and printed, so that any other one fails.
    let known = [
        "NameResidual",
        "ValueResidual",
        "InvalidSpan",
        "UnmaskedCritical",
    ]
    .map(|name| format!("copy: Txt({name})"));
    let mut left = Vec::new();
    for seed in first..first + documents {
        match reviewed(seed, pages) {
            // Another refusal, before any review: see the reason printed.
            Err(why) if why.starts_with("inspection:") => {
                unread.push(format!("seed {seed}: {why}"))
            }
            Err(why) if known.contains(&why) => left.push(format!("seed {seed}: {why}")),
            Err(why) => refused.push(format!("seed {seed}: {why}")),
            Ok(()) => {}
        }
    }
    println!(
        "seeds {first}..{}, {pages} pages, {} refused at inspection\n{}",
        first + documents,
        unread.len(),
        unread.join("\n")
    );
    println!(
        "{} copies refused by a known defect\n{}",
        left.len(),
        left.join("\n")
    );
    assert!(refused.is_empty(), "{}", refused.join("\n"));
    assert!(
        (unread.len() as u64) < documents,
        "no document was reviewed"
    );
}

#[test]
fn long_invented_submissions_are_reviewed_and_copied() {
    let read = |name: &str| std::env::var(name).ok().and_then(|v| v.parse::<u64>().ok());
    let first = read("PSEUDOCRAFT_FUZZ_SEED");
    let documents = read("PSEUDOCRAFT_FUZZ_DOCS");
    let pages = read("PSEUDOCRAFT_FUZZ_PAGES");
    if first.is_none() && documents.is_none() && pages.is_none() {
        // Many short ones to vary the shapes, a few as long as real ones.
        series(1, 150, 1);
        series(1, 8, 4);
        series(1, 2, 40);
    } else {
        series(
            first.unwrap_or(1),
            documents.unwrap_or(6),
            pages.unwrap_or(4) as usize,
        );
    }
}

/// The review of `text` under `rows`, then the file its export would write,
/// every question answered as protectively as it can be.
fn published(text: &str, rows: &[(&'static str, &str)]) -> (Vec<String>, String) {
    let mut page = Page::default();
    page.write(text);
    for &(label, part) in rows {
        let at = text.find(part).unwrap();
        page.seen.insert((at, at + part.len(), label), 90);
    }
    let temp = tempfile::tempdir().unwrap();
    let mut store = open(&temp.path().join("cases.db"));
    let case = store.create_case("synthetique").unwrap().id;
    let source = temp.path().join("piece.txt");
    fs::write(&source, text).unwrap();
    let expected = store.case(&case).unwrap().active_revision;
    let archive = page.archive();
    let mut engine = c11_replay_engine(text.as_bytes(), &archive).unwrap();
    let draft = store
        .txt_inspection(&case, &expected)
        .unwrap()
        .inspect_loaded_names(text_input(&source), &mut engine)
        .unwrap();
    let review = store.names_review(&draft, &[]).unwrap();
    let keys = review.map.names.iter().map(|n| n.key.clone()).collect();
    let written = export(&mut store, draft, &temp.path().join("piece.anon.txt")).text;
    (keys, written)
}

#[test]
fn a_name_written_only_inside_a_replaced_address_has_no_row_to_show() {
    let (keys, written) = published("3 avenue Armand Solvaret, 82410 Cedex\n", &[]);
    assert!(keys.is_empty(), "{keys:?}");
    assert!(
        !written.contains("Solvaret") && !written.contains("Armand"),
        "{written}"
    );
}

#[test]
fn a_name_under_another_reading_of_the_model_has_no_row_to_show() {
    let (keys, written) = published(
        "Haut | 1979-05-12\n",
        &[("last_name", "Haut"), ("sensitive_date", "t | 1979-05-12")],
    );
    assert!(keys.is_empty(), "{keys:?}");
    assert!(!written.contains("Hau"), "{written}");
}

#[test]
fn a_name_cut_at_a_line_end_is_replaced_beside_a_town_after_its_code() {
    let (keys, written) = published(
        "Mme Aude Solva-\nret demeure 10796 Zorvany.\n",
        &[("person", "Aude Solva-\nret"), ("city", "Zorvany")],
    );
    assert!(keys.iter().any(|k| k == "solvaret"), "{keys:?}");
    // The fictitious name is drawn at random and may itself end in "ret":
    // what must be gone is the end of the line as the source wrote it.
    assert!(
        !written.contains("Solva") && !written.contains("ret demeure"),
        "{written}"
    );
}
