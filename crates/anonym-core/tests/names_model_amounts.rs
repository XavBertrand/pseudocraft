//! A model proposal over amounts is no identifier, and the user has the last
//! word on an ill-formed one. Invented values only.
#![cfg(all(feature = "nominal-dictionary", feature = "nemo-replay"))]
use anonym_core::{
    nemo_replay::c11_archive::replay_c11_hybrid_before_s2,
    txt::{
        ReviewDecision, TxtError, TxtSession,
        nominal_dictionary::{inspect_standard_review, prepare_export},
    },
};
use sha2::{Digest, Sha256};

const AMOUNTS: &str = "Retenue\n24,50\n99,03\n165,04\n288,57\n2 249,27\n148,30\n";

/// The questions asked about `text` when the model proposes `value` as
/// `label`, whether each may stay in clear, and the copy under `answer`.
fn review(
    text: &str,
    label: &str,
    value: &str,
    answer: ReviewDecision,
) -> (Vec<(String, bool)>, Result<String, TxtError>) {
    let start = text.find(value).unwrap();
    let end = start + value.len();
    let mut session = TxtSession::with_seed([7; 32]);
    let archive = serde_json::to_vec(&serde_json::json!({
        "schema": 1, "contract": "c11-decoded-pre-s2-exact-v1",
        "source_sha256": format!("{:x}", Sha256::digest(text)),
        "complete": true, "window_count": 1, "decoded_unique_rows": 1,
        "rows": [{"label": label, "score": 0.96, "utf8": [start, end],
            "chars": [text[..start].chars().count(), text[..end].chars().count()]}],
    }))
    .unwrap();
    let input = text.as_bytes();
    let report = replay_c11_hybrid_before_s2(input, &archive, &session, &[])
        .unwrap_or_else(|e| panic!("{label} {value:?} {e:?}"));
    let (standard, plan) = inspect_standard_review(&session, input, &report, &[]).unwrap();
    let pending = serde_json::to_value(&plan.pending).unwrap();
    let asked = standard
        .identifier_reviews()
        .iter()
        .zip(pending.as_array().unwrap())
        .map(|(row, item)| {
            let span = row.span();
            let keep = item["canKeepInClear"].as_bool().unwrap();
            (text[span.start..span.end].to_owned(), keep)
        })
        .collect::<Vec<_>>();
    let answers = vec![answer; asked.len()];
    let copy = prepare_export(&session, input, &report, &[], &answers)
        .map(|ready| String::from_utf8(session.rewrite(input, ready).unwrap().bytes).unwrap());
    (asked, copy)
}

#[test]
fn a_proposal_made_of_amounts_is_dropped_without_a_question() {
    for label in ["phone_number", "iban", "bank_account", "card_number"] {
        for value in [
            "03\n165,04\n288",
            "99,03\n165,04\n288,57",
            "165,04",
            "04\n288,57\n2 249,27\n148",
        ] {
            let (asked, copy) = review(AMOUNTS, label, value, ReviewDecision::Automatic);
            assert_eq!(asked, [], "{label} {value:?}");
            assert_eq!(copy.unwrap(), AMOUNTS, "{label} {value:?}");
        }
    }
    // Amounts, rates and totals, one to three on a line.
    for text in [
        "Salaire de base 151,67 14,8300 2 249,27\nCumul 29 634,00 24 013,44\n",
        "Taux\n4,010\t99,03\t148,43\n6,800\t165,04\nTotal 288,57\n",
    ] {
        for value in [
            "67 14,8300 2",
            "634,00 24",
            "010\t99,03\t148",
            "800\t165,04\nTotal",
        ] {
            if !text.contains(value) || value.ends_with("Total") {
                continue;
            }
            let (asked, copy) = review(text, "phone_number", value, ReviewDecision::Automatic);
            assert_eq!(asked, [], "{value:?}");
            assert_eq!(copy.unwrap(), text, "{value:?}");
        }
    }
}

/// With something else than amounts, the proposal is asked about whole
/// numbers, and may stay.
#[test]
fn a_proposal_holding_more_than_amounts_is_asked_and_may_stay() {
    let text = "Contact Tel 165,04 ici\n";
    let (asked, copy) = review(text, "phone_number", "Tel 165", ReviewDecision::Keep);
    assert_eq!(asked, [("Tel 165,04".to_owned(), true)]);
    assert_eq!(copy.unwrap(), text);
    let text = "Lot 165,04 77 ici\n";
    let (asked, copy) = review(text, "phone_number", "04 77", ReviewDecision::Keep);
    assert_eq!(asked, [("165,04 77".to_owned(), true)]);
    assert_eq!(copy.unwrap(), text);
}

#[test]
fn only_a_model_proposal_of_an_invalid_form_may_stay() {
    for (label, value) in [
        ("phone_number", "12 34"),
        ("phone_number", "2026 118"),
        ("iban", "99 88 77"),
    ] {
        let text = format!("Code {value} noté.\n");
        let (asked, copy) = review(&text, label, value, ReviewDecision::Keep);
        assert_eq!(asked, [(value.to_owned(), true)], "{label}");
        assert_eq!(copy.unwrap(), text, "{label}");
        // Without the explicit choice it is replaced, as before.
        let (_, copy) = review(&text, label, value, ReviewDecision::Automatic);
        assert!(!copy.unwrap().contains(value), "{label}");
    }
    // A valid form stays mandatory, whoever found it.
    for (label, value) in [
        ("phone_number", "01 99 00 00 54"),
        ("iban", "FR76 3000 6000 0112 3456 7890 189"),
        ("card_number", "4111 1111 1111 1111"),
    ] {
        let text = format!("Code {value} noté.\n");
        let (asked, copy) = review(&text, label, value, ReviewDecision::Keep);
        assert!(asked.iter().all(|(_, keep)| !keep), "{label}: {asked:?}");
        assert!(copy.map_or(true, |copy| !copy.contains(value)), "{label}");
    }
}

const SLIP: &str = "Matricule 00417 Siret 83917402600017 / 8411Z\nBase 1.824 12.047 151,67\nCotisation 3.412,18 0,755 25,76- 71,13-\nTranche 3.412,18 6,900 235,44- 291,74-\nPrime 02/26 2,00 118,344 236,69\nAbsence 02/26 2,00- 118,344 236,69-\nTotal 2 249,27 148,30\n";

/// The copy of `text` under `answer` when the model proposes `rows`, and
/// whether each question may stay in clear.
fn proposals(
    text: &str,
    rows: &[(&str, usize, usize)],
    answer: ReviewDecision,
) -> Result<(Vec<(String, bool)>, String), TxtError> {
    let mut session = TxtSession::with_seed([7; 32]);
    let chars = |b: usize| text[..b].chars().count();
    let json: Vec<_> = rows
        .iter()
        .map(|&(label, s, e)| {
            serde_json::json!({"label": label, "score": 0.96, "utf8": [s, e],
                "chars": [chars(s), chars(e)]})
        })
        .collect();
    let archive = serde_json::to_vec(&serde_json::json!({
        "schema": 1, "contract": "c11-decoded-pre-s2-exact-v1",
        "source_sha256": format!("{:x}", Sha256::digest(text)),
        "complete": true, "window_count": 1, "decoded_unique_rows": rows.len(),
        "rows": json,
    }))
    .unwrap();
    let input = text.as_bytes();
    let report = replay_c11_hybrid_before_s2(input, &archive, &session, &[])
        .map_err(|_| TxtError::StaleReport)?;
    let (standard, plan) = inspect_standard_review(&session, input, &report, &[])?;
    let pending = serde_json::to_value(&plan.pending).unwrap();
    let asked: Vec<_> = standard
        .identifier_reviews()
        .iter()
        .zip(pending.as_array().unwrap())
        .map(|(row, item)| {
            let span = row.span();
            let keep = item["canKeepInClear"].as_bool().unwrap();
            (text[span.start..span.end].to_owned(), keep)
        })
        .collect();
    let answers = vec![answer; asked.len()];
    let ready = prepare_export(&session, input, &report, &[], &answers)?;
    let copy = String::from_utf8(session.rewrite(input, ready)?.bytes).unwrap();
    Ok((asked, copy))
}

/// Two proposals apart from each other fall in the same number: the number is
/// shared between them, and no part of it stays in clear.
#[test]
fn two_proposals_in_one_number_do_not_overlap() {
    let text = "Code 4021,18 lot fin\n";
    let rows = [("phone_number", 0, 9), ("iban", 10, 16)];
    for answer in [ReviewDecision::Automatic, ReviewDecision::Keep] {
        let automatic = matches!(answer, ReviewDecision::Automatic);
        let (_, copy) = proposals(text, &rows, answer).unwrap();
        if automatic {
            assert!(!copy.contains("4021") && !copy.contains(",18"), "{copy}");
        }
    }
    // Both halves of a valid telephone stay hidden, whatever each was called.
    let text = "Tel 06.12.34.56.78 noté\n";
    for labels in [["phone_number", "phone_number"], ["phone_number", "iban"]] {
        let rows = [(labels[0], 4, 9), (labels[1], 13, 18)];
        let (asked, copy) = proposals(text, &rows, ReviewDecision::Keep).unwrap();
        assert!(asked.iter().all(|(_, keep)| !keep), "{asked:?}");
        assert!(!copy.contains("06.12") && !copy.contains("56.78"), "{copy}");
    }
}

/// Whatever the model proposes over figures, the ranges never overlap.
#[test]
fn no_proposal_makes_the_ranges_overlap() {
    let labels = [
        "phone_number",
        "iban",
        "bank_account",
        "card_number",
        "person",
        "location",
    ];
    let mut seed: u64 = 42;
    let mut random = |below: usize| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed % below as u64) as usize
    };
    let starts: Vec<usize> = SLIP.char_indices().map(|x| x.0).collect();
    let trimmed = |a: usize, b: usize| {
        let value = &SLIP[a..b.max(a)];
        let start = a + value.len() - value.trim_start().len();
        (start, start + value.trim().len())
    };
    let mut overlaps = Vec::new();
    for _ in 0..600 {
        let i = random(starts.len() - 40);
        let (a, b) = trimmed(starts[i], starts[i + 3 + random(14)]);
        let j = i + 8 + random(12);
        let (c, d) = trimmed(
            starts[j],
            starts[(j + 3 + random(14)).min(starts.len() - 1)],
        );
        if b <= a || d <= c || c < b {
            continue;
        }
        let rows = [(labels[random(4)], a, b), (labels[random(6)], c, d)];
        let rows = &rows[..1 + usize::from(random(3) > 0)];
        for answer in [ReviewDecision::Automatic, ReviewDecision::Keep] {
            if matches!(proposals(SLIP, rows, answer), Err(TxtError::InvalidSpan)) {
                overlaps.push(
                    rows.iter()
                        .map(|r| (r.0, &SLIP[r.1..r.2]))
                        .collect::<Vec<_>>(),
                );
            }
        }
    }
    assert!(
        overlaps.is_empty(),
        "{}: {:?}",
        overlaps.len(),
        &overlaps[..1]
    );
}

/// Thousands marked with a point and a minus written after are amounts too.
#[test]
fn amounts_with_points_and_a_final_minus_are_no_question() {
    for text in [
        "Base 1.824 12.047 151,67\n",
        "Cotisation 3.412,18 0,755 25,76- 71,13-\n",
        "Tranche 1.234.567,89 6,900 235,44- 291,74-\n",
    ] {
        let value = &text[text.find(' ').unwrap() + 1..text.len() - 1];
        for label in ["phone_number", "iban", "card_number"] {
            let (asked, copy) = review(text, label, value, ReviewDecision::Automatic);
            assert_eq!(asked, [], "{label} {value:?}");
            assert_eq!(copy.unwrap(), text, "{label} {value:?}");
        }
    }
    // Numbers with points and no amount beside them stay a question, and a
    // telephone written with points stays hidden beside an amount.
    let text = "Lot 12.047 noté\n";
    let (asked, _) = review(text, "phone_number", "12.047", ReviewDecision::Keep);
    assert_eq!(asked, [("12.047".to_owned(), true)]);
    for text in [
        "Réf 06.12.34.56.78 25,76- fin\n",
        "Réf 839.174.026.00017 25,76- fin\n",
    ] {
        let value = &text["Réf ".len()..text.len() - " fin\n".len()];
        let identifier = value.split(' ').next().unwrap();
        let (_, copy) = review(text, "phone_number", value, ReviewDecision::Automatic);
        let copy = copy.unwrap();
        assert!(!copy.contains(identifier), "{copy}");
    }
}

/// No possible identifier is dropped with the amounts beside it, before or
/// after, on one line or two.
#[test]
fn a_possible_identifier_beside_an_amount_is_still_asked() {
    for number in [
        "839.174.026",
        "839 174 026",
        "839.174 026",
        "01 99 00 00 54",
        "01.99.00.00.54",
        "839 174 026 00017",
        "839.174.026.00017",
    ] {
        for value in [
            format!("{number} 412,18"),
            format!("{number}\n412,18"),
            format!("412,18 {number}"),
            format!("412,18\n{number}"),
        ] {
            let text = format!("Réf {value} fin\n");
            for label in ["phone_number", "iban"] {
                let (asked, copy) = review(&text, label, &value, ReviewDecision::Automatic);
                let copy = copy.unwrap();
                // A rule may hide it outright: it is never simply left.
                assert!(
                    !asked.is_empty() || !copy.contains(number),
                    "{label} {value:?}: {copy}"
                );
            }
        }
    }
}

/// Space-marked thousands end with their amount on their own line, two groups
/// at most before it.
#[test]
fn thousands_end_with_their_amount_on_one_line() {
    for value in ["1 234 567,89", "2 249,27 148,30", "12.047 1.824 151,67"] {
        let text = format!("Cumul {value}\n");
        let (asked, copy) = review(&text, "iban", value, ReviewDecision::Automatic);
        assert_eq!(asked, [], "{value:?}");
        assert_eq!(copy.unwrap(), text, "{value:?}");
    }
    for value in ["174 026\n412,18", "1 174 026 412,18"] {
        let text = format!("Cumul {value}\n");
        let (asked, _) = review(&text, "iban", value, ReviewDecision::Automatic);
        assert!(!asked.is_empty(), "{value:?}");
    }
}

/// The dashes an OCR writes for the minus of an amount.
const DASHES: [char; 6] = ['-', '‐', '‑', '–', '—', '−'];

#[test]
fn an_amount_keeps_its_dash_whichever_the_ocr_writes() {
    let mut asked = Vec::new();
    for dash in DASHES {
        for separator in [" ", "\n"] {
            for (first, second) in [("318,06", "274,02"), ("1 318,06", "4 274,02")] {
                for (first, second) in [
                    (format!("{first}{dash}"), format!("{second}{dash}")),
                    (format!("{dash}{first}"), format!("{dash}{second}")),
                    (format!("{first} {dash}"), format!("{second} {dash}")),
                ] {
                    let text = format!("Retenue\n{first}{separator}{second}\nTotal\n");
                    let proposals_of = [
                        first.clone(),
                        second.clone(),
                        format!("{first}{separator}{second}"),
                        first.trim_matches(dash).trim().to_owned(),
                        format!(
                            "06{}{separator}{}",
                            &first[first.find(",06").unwrap() + 3..],
                            second.chars().take(3).collect::<String>()
                        ),
                        format!("Retenue\n{first}"),
                    ];
                    for label in [
                        "phone_number",
                        "iban",
                        "bank_account",
                        "payment_card",
                        "card_number",
                        "postal_code",
                        "account_number",
                        "street_address",
                        "address",
                        "employee_id",
                    ] {
                        for value in &proposals_of {
                            // "Retenue" is more than amounts.
                            if value.starts_with("Retenue") || !text.contains(value) {
                                continue;
                            }
                            let (questions, copy) =
                                review(&text, label, value, ReviewDecision::Automatic);
                            if !questions.is_empty() || copy.as_deref() != Ok(text.as_str()) {
                                asked.push(format!("{label} {text:?} {value:?} {questions:?}"));
                            }
                        }
                    }
                }
            }
        }
    }
    assert!(
        asked.is_empty(),
        "{}: {:#?}",
        asked.len(),
        &asked[..asked.len().min(5)]
    );
}

/// Written with those dashes, an identifier is still one.
#[test]
fn an_identifier_written_with_those_dashes_is_still_hidden() {
    for dash in DASHES {
        for (label, value) in [
            (
                "phone_number",
                format!("06{dash}12{dash}34{dash}56{dash}78"),
            ),
            ("bank_account", format!("0031{dash}7782{dash}4410")),
            ("employee_id", format!("AB{dash}4172")),
        ] {
            let text = format!("Code {value} noté.\n");
            let (_, copy) = review(&text, label, &value, ReviewDecision::Automatic);
            assert!(!copy.unwrap().contains(&value), "{label} {value}");
        }
    }
}

/// After a postcode, a proposal which touches the town is about its whole name.
#[test]
fn a_town_after_its_postcode_is_read_whole() {
    let mut wrong = Vec::new();
    for town in [
        "MONTCLAIR DU LAC",
        "Montclair-sur-Roche",
        "VAL DE SAINT ORVEL",
    ] {
        // A CEDEX number is hidden with its town; another word stays.
        for (tail, after) in [("", ""), (" CEDEX 09", ""), ("  SIRET", "  SIRET")] {
            let text = format!("Net 24,50\n83000 {town}{tail}\nBrut 99,03\n");
            let start = text.find(town).unwrap();
            let first = start + town.find([' ', '-']).unwrap();
            let last = start + town.rfind([' ', '-']).unwrap() + 1;
            let whole = (start, start + town.len());
            for label in ["city", "street_address", "last_name", "company_name"] {
                for rows in [
                    vec![whole],
                    vec![(start, first)],
                    vec![(last, whole.1)],
                    vec![(start - 6, first)],
                    vec![(start, first), (last, whole.1)],
                ] {
                    let rows: Vec<_> = rows.iter().map(|&(s, e)| (label, s, e)).collect();
                    for answer in [ReviewDecision::Automatic, ReviewDecision::Keep] {
                        let done = proposals(&text, &rows, answer);
                        let Ok((asked, copy)) = done else {
                            wrong.push(format!("{town:?}{tail} {rows:?} {done:?}"));
                            continue;
                        };
                        let pieces = asked
                            .iter()
                            .any(|(value, _)| value != town && town.contains(value.as_str()));
                        let line = copy.lines().nth(1).unwrap();
                        let cut = !line.ends_with(after)
                            || line.contains("CEDEX 09")
                            || line.contains("LAC")
                                && !asked.is_empty()
                                && matches!(answer, ReviewDecision::Automatic);
                        // Hidden, no word of the name is left.
                        let shown = matches!(answer, ReviewDecision::Automatic)
                            && town
                                .split([' ', '-'])
                                .filter(|word| word.len() > 2)
                                .any(|word| line.split([' ', '-']).any(|w| w == word));
                        if pieces || asked.len() > 1 || cut || shown {
                            wrong.push(format!("{town:?}{tail} {rows:?} {asked:?} {line:?}"));
                        }
                    }
                }
            }
        }
    }
    assert!(
        wrong.is_empty(),
        "{}: {:#?}",
        wrong.len(),
        &wrong[..wrong.len().min(8)]
    );
}

/// Neither another line, another cell nor a label is part of the town.
#[test]
fn a_town_stops_at_its_line_its_cell_and_a_label() {
    for text in [
        "83000 MONTCLAIR\nDU LAC\n",
        "83000 MONTCLAIR\tDU LAC\n",
        "83000 MONTCLAIR   DU LAC\n",
        "83000 MONTCLAIR Tel : 12\n",
    ] {
        let start = text.find("MONTCLAIR").unwrap();
        let (asked, copy) = proposals(
            text,
            &[("city", start, start + 9)],
            ReviewDecision::Automatic,
        )
        .unwrap();
        assert!(
            asked.iter().all(|(value, _)| value == "MONTCLAIR"),
            "{text:?} {asked:?}"
        );
        assert!(!copy.contains("MONTCLAIR"), "{text:?} {copy:?}");
        assert!(
            copy.contains("DU LAC") || copy.contains("Tel : 12"),
            "{copy:?}"
        );
    }
}

/// The code written just before a replaced town gives the town away, glued to
/// a word or not.
#[test]
fn a_postcode_goes_with_its_town_even_glued_to_a_word() {
    for text in [
        "Euros83990 BRUMELAC\n",
        "Euros83990 MONTCLAIR\n",
        "Euros 83990 MONTCLAIR\n",
        "NET83 990 MONTCLAIR\n",
        "Euros83990MONTCLAIR\n",
    ] {
        let town = if text.contains("BRUMELAC") {
            "BRUMELAC"
        } else {
            "MONTCLAIR"
        };
        let start = text.find(town).unwrap();
        let rows = [("city", start, start + town.len())];
        let (_, copy) = proposals(text, &rows, ReviewDecision::Automatic).unwrap();
        assert!(
            !copy.contains("83990") && !copy.contains("83 990") && !copy.contains(town),
            "{text:?} {copy:?}"
        );
    }
    // Neither a longer number nor the digits of an amount.
    for text in [
        "Ref 1283990 MONTCLAIR\n",
        "Net 12,83990 MONTCLAIR\n",
        "Net 12.83990 MONTCLAIR\n",
    ] {
        let start = text.find("MONTCLAIR").unwrap();
        let rows = [("city", start, start + 9)];
        let (_, copy) = proposals(text, &rows, ReviewDecision::Automatic).unwrap();
        assert!(copy.contains("83990"), "{text:?} {copy:?}");
    }
    // With no town replaced, the code is not touched.
    for text in ["Euros83990 Total\n", "Euros83990 MONTCLAIR\n"] {
        let (_, copy) = proposals(text, &[], ReviewDecision::Automatic).unwrap();
        assert_eq!(copy, text);
    }
}
