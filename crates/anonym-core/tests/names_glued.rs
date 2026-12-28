#![cfg(all(
    feature = "nominal-dictionary",
    feature = "nemo-replay",
    feature = "identity-diagnostics"
))]
//! A hidden name, town or company written inside another word, on invented text.
use anonym_core::{
    nemo_replay::c11_archive::replay_c11_hybrid_before_s2,
    txt::{
        ByteSpan, ReviewDecision, TxtSession,
        nominal_dictionary::{
            Decision, KeyId, NameDecision, Recategory, inspect_names, inspect_standard_review,
            prepare_export,
        },
    },
};
use serde_json::json;
use sha2::{Digest, Sha256};

enum Choice {
    Leave(&'static str),
    As(&'static str, Recategory),
    NotAName(&'static str),
    Add(&'static str),
}

fn span_of(text: &str, value: &str) -> ByteSpan {
    let start = text.rfind(value).unwrap();
    ByteSpan {
        start,
        end: start + value.len(),
    }
}

/// The exported copy of `text`, every question taking `answer`, and how many
/// there were. The copy restores exactly.
fn copy_of(
    text: &str,
    seen: &[(&str, &str)],
    choices: &[Choice],
    answer: &ReviewDecision,
) -> (String, usize) {
    let mut rows: Vec<_> = seen
        .iter()
        .flat_map(|&(label, value)| {
            text.match_indices(value).map(move |(at, _)| {
                let end = at + value.len();
                let chars = [text[..at].chars().count(), text[..end].chars().count()];
                (
                    at,
                    json!({"label":label,"score":0.96,"utf8":[at,end],"chars":chars}),
                )
            })
        })
        .collect();
    rows.sort_by_key(|row| row.0);
    let rows: Vec<_> = rows.into_iter().map(|row| row.1).collect();
    let capture = serde_json::to_vec(&json!({
        "schema":1,"contract":"c11-decoded-pre-s2-exact-v1",
        "source_sha256":format!("{:x}",Sha256::digest(text.as_bytes())),
        "complete":true,"window_count":1,"decoded_unique_rows":rows.len(),"rows":rows
    }))
    .unwrap();
    let session = TxtSession::with_seed([42; 32]);
    let report = replay_c11_hybrid_before_s2(text.as_bytes(), &capture, &session, &[]).unwrap();
    let base = inspect_names(text.as_bytes(), &report, &[]).unwrap();
    // Every name the review asks about is one, unless a choice says otherwise.
    let answered = base.keys.iter().enumerate().filter(|(_, key)| {
        key.question
            && !choices
                .iter()
                .any(|c| matches!(c, Choice::NotAName(n) if *n == key.key))
    });
    let mut decisions: Vec<Decision> = choices
        .iter()
        .map(|choice| Decision {
            revision: base.revision,
            name: match *choice {
                Choice::Leave(value) => NameDecision::LeaveSensitive {
                    span: span_of(text, value),
                },
                Choice::As(value, category) => NameDecision::Recategorize {
                    span: span_of(text, value),
                    category,
                },
                Choice::NotAName(key) => NameDecision::NotAName {
                    key: KeyId(base.keys.iter().position(|k| k.key == key).unwrap()),
                },
                Choice::Add(value) => NameDecision::AddName {
                    span: span_of(text, value),
                },
            },
        })
        .collect();
    decisions.extend(answered.map(|(at, _)| Decision {
        revision: base.revision,
        name: NameDecision::IsName { key: KeyId(at) },
    }));
    let (standard, _) =
        inspect_standard_review(&session, text.as_bytes(), &report, &decisions).unwrap();
    let asked = standard.identifier_reviews().len();
    let answers = vec![answer.clone(); asked];
    let ready = prepare_export(&session, text.as_bytes(), &report, &decisions, &answers)
        .unwrap_or_else(|error| panic!("{text}: {}", error.code()));
    let mut session = TxtSession::with_seed([42; 32]);
    let result = session
        .rewrite(text.as_bytes(), ready)
        .unwrap_or_else(|error| panic!("{text}: {}", error.code()));
    let output = String::from_utf8(result.bytes.clone()).unwrap();
    assert_eq!(result.restore(&output).plain_text, text);
    (output, asked)
}

fn folded(c: char) -> char {
    match c.to_lowercase().next().unwrap() {
        'é' | 'è' | 'ê' | 'ë' => 'e',
        other => other,
    }
}

/// Whether `name` reads in `copy` between digits, underscores, other
/// non-letters or a change of case.
fn readable(copy: &str, name: &str) -> bool {
    let copy: Vec<char> = copy.chars().collect();
    let name: Vec<char> = name.chars().map(folded).collect();
    let starts = |a: Option<&char>, b: char| {
        a.is_none_or(|a| !a.is_alphabetic() || a.is_lowercase() && b.is_uppercase())
    };
    (0..copy.len().saturating_sub(name.len() - 1)).any(|at| {
        let end = at + name.len();
        copy[at..end]
            .iter()
            .map(|&c| folded(c))
            .eq(name.iter().copied())
            && starts(at.checked_sub(1).map(|i| &copy[i]), copy[at])
            && copy.get(end).is_none_or(|&next| {
                !next.is_alphabetic() || next.is_uppercase() && copy[end - 1].is_lowercase()
            })
    })
}

const SEEN: &[(&str, &str)] = &[("person", "Zarvil"), ("city", "Brumanges")];

#[test]
fn a_hidden_name_is_not_left_readable_in_another_word() {
    for word in [
        "Zarvil2026",
        "Zarvil_26",
        "2026Zarvil",
        "zarvil2026",
        "ZARVIL2026",
        "ZarvilTemesta",
        "TemestaZarvil",
        "zarvil_Brumanges",
        "Zarvil2026-bis",
        "brumanges2026",
        "XyBrumanges_1",
    ] {
        let text = format!("Mme Zarvil habite à Brumanges. Accès : {word}.\n");
        let (copy, asked) = copy_of(&text, SEEN, &[], &ReviewDecision::Substitute);
        assert_eq!(asked, 0, "{word}");
        assert!(!copy.contains(word), "{copy}");
        for name in ["Zarvil", "Brumanges"] {
            assert!(!readable(&copy, name), "{name}: {copy}");
        }
    }
}

#[test]
fn whatever_is_glued_no_hidden_name_reads_at_a_limit() {
    let prefixes = ["", "2026", "_", "x_", "Ab", "26ab_"];
    let suffixes = ["", "2026", "_26", "Temesta", "26ab", "_x_1"];
    let writings = ["Zarvil", "zarvil", "ZARVIL", "Brumanges"];
    for writing in writings {
        let words: Vec<String> = prefixes
            .iter()
            .flat_map(|p| suffixes.iter().map(move |s| format!("{p}{writing}{s}")))
            .collect();
        let text = format!(
            "Mme Zarvil habite à Brumanges. Accès : {}.\n",
            words.join(" ; ")
        );
        let (copy, _) = copy_of(&text, SEEN, &[], &ReviewDecision::Substitute);
        for name in ["Zarvil", "Brumanges"] {
            assert!(!readable(&copy, name), "{writing}, {name}: {copy}");
        }
    }
}

#[test]
fn a_hyphen_still_keeps_what_follows_and_longer_words_stay() {
    let text = "M. Martin et Mme Rose Zarvil signent. Code Zarvil-2026.\n\
                Martine et un Martiniquais voient Rosement, dit Martinet.\n";
    let seen = [("person", "Martin"), ("person", "Rose Zarvil")];
    let others = ["martine", "martiniquais", "martinet"].map(Choice::NotAName);
    let (copy, _) = copy_of(text, &seen, &others, &ReviewDecision::Substitute);
    assert!(copy.contains("-2026."), "{copy}");
    for word in ["Martine ", "Martiniquais", "Rosement", "Martinet"] {
        assert!(copy.contains(word), "{word}: {copy}");
    }
}

#[test]
fn a_short_name_or_a_single_letter_before_is_asked() {
    for (name, word) in [("Zarvil", "czarvil"), ("Ylo", "Ylo2026")] {
        let text = format!("Mme {name} est là. Accès : {word}.\n");
        let seen = [("person", name)];
        let (hidden, asked) = copy_of(&text, &seen, &[], &ReviewDecision::Substitute);
        assert_eq!(asked, 1, "{word}");
        assert!(!hidden.contains(word), "{hidden}");
        let (kept, _) = copy_of(&text, &seen, &[], &ReviewDecision::Keep);
        assert!(kept.contains(word), "{kept}");
    }
}

#[test]
fn what_the_user_decides_of_the_name_holds_inside_words() {
    let text = "Mme Zarvil est là. Accès : Zarvil2026, puis Quorvex2026.\nQuorvex aboie.\n";
    let seen = [("person", "Zarvil")];
    let protective = ReviewDecision::Substitute;
    let (copy, _) = copy_of(text, &seen, &[Choice::NotAName("zarvil")], &protective);
    assert!(copy.contains("Zarvil2026"), "{copy}");
    assert!(copy.contains("Quorvex2026"), "{copy}");
    let (copy, _) = copy_of(text, &seen, &[Choice::Add("Quorvex")], &protective);
    for name in ["Zarvil", "Quorvex"] {
        assert!(!readable(&copy, name), "{copy}");
    }
}

#[test]
fn a_glued_word_is_left_or_renamed_like_any_other() {
    let text = "Mme Zarvil est là. Accès : Zarvil2026, puis czarvil.\n";
    let seen = [("person", "Zarvil")];
    let protective = ReviewDecision::Substitute;
    let (copy, _) = copy_of(text, &seen, &[Choice::Leave("Zarvil2026")], &protective);
    assert!(copy.contains("Zarvil2026"), "{copy}");
    assert!(!copy.contains("Mme Zarvil"), "{copy}");
    for category in [
        Recategory::Person,
        Recategory::Address,
        Recategory::Place,
        Recategory::Organization,
        Recategory::Date,
        Recategory::Phone,
        Recategory::Email,
        Recategory::Reference,
        Recategory::OfficialNumber,
        Recategory::Other,
    ] {
        for word in ["Zarvil2026", "czarvil"] {
            let (copy, _) = copy_of(text, &seen, &[Choice::As(word, category)], &protective);
            assert!(!copy.contains(word), "{word}, {category:?}: {copy}");
        }
    }
}
