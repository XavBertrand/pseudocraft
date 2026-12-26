use super::{
    ByteSpan, Category, Confidence, Detection, DetectionSource, TxtError,
    date::{ParsedDate, date_value_pattern},
    identity::person_name,
    observations::{Admission, Evidence, ObservationRegistry},
    protected::tabular_header_labels,
    surface::{boundary, canonical},
};
use regex::Regex;
use std::sync::LazyLock;
use time::{Date, Month};

// Exact role phrases only. A title followed by a proper name, an expanded
// organization name or location, or part of such a span must not qualify.
pub(super) fn generic_professional_role(surface: &str, before: &str) -> bool {
    let folded = canonical(surface);
    let normalized = folded.split_whitespace().collect::<Vec<_>>().join(" ");
    let (title, qualifier) = normalized.split_once(' ').unwrap_or((&normalized, ""));
    match (title, qualifier) {
        ("juge", jurisdiction) if !jurisdiction.is_empty() => matches!(
            jurisdiction,
            "aux affaires familiales"
                | "des enfants"
                | "de l'application des peines"
                | "des libertés et de la détention"
        ),
        ("conseiller" | "conseillère", specialty) => {
            specialty == "prud'homal" || specialty == "prud'homale"
        }
        (
            "maire" | "préfet" | "préfète" | "greffier" | "greffière" | "salarié" | "salariée"
            | "gérant" | "gérante" | "juge",
            "",
        ) => professional_role_field(before),
        _ => false,
    }
}

/// A complete labelled role is not a nominative field.
pub(super) fn professional_role_field(before: &str) -> bool {
    let line = before
        .rsplit(['\n', '\r', '\t'])
        .next()
        .unwrap_or("")
        .trim_end();
    line.strip_suffix(':').is_some_and(|label| {
        matches!(
            canonical(label.trim()).as_str(),
            "fonction" | "rôle" | "profession" | "poste"
        )
    })
}

pub(super) const MONTHS: [&str; 12] = [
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

pub(super) fn detections(text: &str) -> Vec<Detection> {
    detections_observed(text, None)
}

pub(super) fn detections_observed(
    text: &str,
    mut observations: Option<&mut ObservationRegistry>,
) -> Vec<Detection> {
    static RULES: LazyLock<Vec<(Category, Regex)>> = LazyLock::new(|| {
        use Category::*;
        [
            (Email, r"(?i)(?<v>[a-z0-9.!#$%&'*+/=?^_`{|}~-]+@[a-z0-9]+(?:[.-][a-z0-9]+)*\.[a-z]{2,63})"),
            (PhoneNumber, r"(?i)(?<v>(?:0[1-9]|(?:\+33|0033)[ .\-\x{a0}\x{202f}]?(?:\(0\)[ .\-\x{a0}\x{202f}]?)?[1-9])(?:[ .\-\x{a0}\x{202f}]?[0-9]{2}){4})"),
            (PhoneNumber, r"(?:^|[^0-9/])(?<v>0[1-9](?:/[0-9]{2}){4})(?:$|[^0-9/])"),
            // An OCR reads the I of a label as 1 or l, and a stroke may separate.
            (Siret, r"(?i)\bS[I1L]RET[ :\t/]+(?<v>[0-9]{3}(?:[ \x{a0}\x{202f}]?[0-9]{3}){2}[ \x{a0}\x{202f}]?(?:/[ \x{a0}\x{202f}]?)?[0-9]{5})"),
            (Siren, concat!(
                r"(?ix)\b(?:",
                r"S[I1L]REN(?:[\p{Zs}\t]+n[°º])?(?:[\p{Zs}\t]{0,16}[:=/][\p{Zs}\t]{0,16}|[\p{Zs}\t]{1,16})",
                r"|RCS(?:[\p{Zs}]+(?:de[\p{Zs}]+|d['’])(?:[\p{L}][\p{L}\p{M}'’\-]{0,23}[\p{Zs}]+){0,3}[\p{L}][\p{L}\p{M}'’\-]{0,23}[\p{Zs}\t]{1,16}sous[\p{Zs}]+le|(?:[\p{Zs}\t]{1,16}sous[\p{Zs}]+le)?)",
                r"[\p{Zs}\t]{1,16}(?:numéro|n[°º])[\p{Zs}\t]{0,16}:?[\p{Zs}\t]{0,16}",
                r")(?<v>[0-9]{3}(?:[\x20\x{a0}\x{202f}]?[0-9]{3}){2})",
            )),
            (Date, concat!(
                r"(?imx)(?:",
                r"\bdate[\p{Zs}\t]+de[\p{Zs}\t]+naissance(?:[\p{Zs}]+(?:du[\p{Zs}]+titulaire|de[\p{Zs}]+la[\p{Zs}]+personne))?",
                r"(?:[\p{Zs}\t]{0,16}:[\p{Zs}\t]{0,16}(?:\r?\n[\p{Zs}\t]{0,16})?|[\p{Zs}\t]{0,16}\r?\n[\p{Zs}\t]{0,16}|[\p{Zs}\t]{1,16})",
                r"|(?:^|[|\t])[\p{Zs}\t]{0,16}naissance[\p{Zs}\t]{0,16}:[\p{Zs}\t]{0,16}",
                r"|\bn(?:é|e\p{M}?)(?:e|\(e\)|[·.]e)?[\p{Zs}]{1,8}le(?:[\p{Zs}\t]{0,16}:[\p{Zs}\t]{0,16}|[\p{Zs}\t]{1,16})",
                r")",
                "(?<v>",
                date_value_pattern!(),
                ")",
            )),
            (CaseId, r"(?i)\b(?:dossier(?:[ \t]+n[°º])?|(?:n[°º][ \t]+)?RG)[ :\t]+(?<v>[A-Z]-[0-9]{4}-[A-Z]{2}|[0-9]{2}/[0-9]{5})"),
            (Username, r"(?i)\b(?:identifiant[ \t]+(?:applicatif|de[ \t]+connexion)|nom[ \t]+d['’]utilisateur|login|(?:ouvrez|ouvrir)[ \t]+(?:votre|mon|son)[ \t]+(?:espace|compte)[ \t]+(?:avec|utilisez))[ :\t=]+[«\x22]?[ \t]*(?<v>[a-z0-9][a-z0-9_.-]{1,62}[a-z0-9])"),
            (Username, r"(?i)[—–][\p{Zs}]*Compte[\p{Zs}]+(?<v>[a-z0-9][a-z0-9_.-]{1,62}[a-z0-9])[\p{Zs}]+[—–][\p{Zs}]*Dernière[\p{Zs}]+connexion\b"),
            (EmployeeId, r"(?i)\b(?:identifiant[\p{Zs}]+(?:interne[\p{Zs}]+)?RH|matricule(?:[\p{Zs}]+(?:RH|salarié))?)[\p{Zs}]*[:=][\p{Zs}]*(?<v>[A-Z0-9][A-Z0-9._/-]{2,23})"),
            (DrivingLicence, r"(?i)\b(?:numéro[\p{Zs}]+de[\p{Zs}]+)?permis[\p{Zs}]+de[\p{Zs}]+conduire(?:[\p{Zs}]+n[°º])?(?:[\p{Zs}]*[:=])?[\p{Zs}]*(?:\r?\n[\p{Zs}]{0,20})?(?<v>[0-9]{2}[A-Z]{2}[0-9]{5,8}|[0-9]{12})"),
            (Passport, r"(?i)\bpasseport(?:[ \t]+n[°º])?[ :\t]+(?<v>[0-9]{2}[A-Z]{2}[0-9]{5})"),
            (LicensePlate, r"(?i)(?<v>[A-Z]{2}-[0-9]{3}-[A-Z]{2})"),
            (Address, r"(?ix)\b(?:domicili[ée](?:e|s|es)?|r[ée]sidant(?:e|s|es)?)[\p{Zs}]+(?:au|à[\p{Zs}]+la|à|en)[\p{Zs}]+
                (?<v>(?:(?:rue|avenue|boulevard|impasse|allée|chemin|route|place|passage|cours)[\p{Zs}]+
                [\p{L}\p{M}'’-]+(?:[\p{Zs}]+[\p{L}\p{M}'’-]+){0,7}|(?-i:\p{Lu}[\p{L}\p{M}'’-]{2,36}))
                [\p{Zs}]+[0-9]{1,5})(?:,[\p{Zs}]+(?:[\x22«“‘(\[][\p{Zs}]{0,4})?\p{L}|[;.]|$)"),
            (Address, r"(?ix)
                (?<v>(?:(?:bâtiment|immeuble|résidence)[\x20\t]+[\p{L}\p{M}0-9'-]+[\x20\t]*\r?\n)?
                [0-9]{1,5}(?:[\x20\t]*(?:bis|ter|quater))?[\x20\t]+
                (?:rue|avenue|boulevard|impasse|allée|chemin|route|place|quai|passage|cours)[\x20\t]+
                [\p{L}\p{M}0-9'’-]+(?:[\x20\t]+[\p{L}\p{M}0-9'’-]+){0,8}?
                (?:[\x20\t]*,[\x20\t]*|[\x20\t]*\r?\n[\x20\t]*)[0-9]{5}[\x20\t]+
                (?-i:\p{Lu}[\p{L}\p{M}'’-]*(?:[\x20\t]+\p{Lu}[\p{L}\p{M}'’-]*){0,3}))"),
        ].into_iter().map(|(category, pattern)| (category, Regex::new(pattern).unwrap())).collect()
    });
    let mut result = Vec::new();
    for (category, rule) in RULES.iter() {
        for captures in rule.captures_iter(text) {
            let value = captures.name("v").expect("rule has a value group");
            let span = ByteSpan {
                start: value.start(),
                end: value.end(),
            };
            let item = Detection {
                span,
                category: *category,
                confidence: Confidence(1.0),
                source: DetectionSource::Rule,
                identity: None,
            };
            let accepted = boundary(text, span.start, span.end, false)
                && valid(
                    *category,
                    value.as_str(),
                    &text[..span.start],
                    &text[span.end..],
                );
            if !accepted {
                if let Some(registry) = observations.as_deref_mut() {
                    registry.rule(&item).reject(Evidence::RuleValidation);
                }
                continue;
            }
            result.push(item);
        }
    }
    let mut fields = school_fields(text);
    fields.extend(school_report_ocr_fields(text));
    fields.sort_by_key(|field| field.span.start);
    let address_fields: Vec<_> = fields
        .iter()
        .filter(|field| field.category == Category::Address)
        .map(|field| field.span)
        .collect();
    result.retain(|candidate| {
        let keep = candidate.category != Category::Address
            || address_fields
                .get(address_fields.partition_point(|field| field.end <= candidate.span.start))
                .is_none_or(|field| {
                    field.start > candidate.span.start || field.end < candidate.span.end
                });
        if !keep && let Some(registry) = observations.as_deref_mut() {
            registry
                .rule(candidate)
                .reject(Evidence::ReconciledRuleField);
        }
        keep
    });
    result.extend(fields);
    for span in register_numbers(text) {
        let meets = |d: &Detection| d.span.start < span.end && span.start < d.span.end;
        if luhn_digits(&text[span.start..span.end]) && !result.iter().any(meets) {
            result.push(Detection {
                span,
                category: Category::Siren,
                confidence: Confidence(1.0),
                source: DetectionSource::Rule,
                identity: None,
            });
        }
    }
    result.extend(wrapped_phone_values(text));
    result.extend(dash_wrapped_phone_values(text));
    result.extend(typed_table_values(text));
    if let Some(registry) = observations {
        for item in &result {
            registry.rule(item).admission = Admission::Accepted;
        }
    }
    result
}

/// A phone value in a labelled plain-text field can wrap once. Do not join
/// unlabelled lines, cross a table cell, or take the prefix of a longer number.
fn wrapped_phone_values(text: &str) -> impl Iterator<Item = Detection> + '_ {
    static WRAPPED: LazyLock<Regex> = LazyLock::new(|| {
        const SPACE: &str = r"[\p{Zs}]{0,8}";
        const SEP: &str = r"(?:[\p{Zs}.\-]{0,3}|[\p{Zs}]{0,8}\r?\n[\p{Zs}]{1,24})";
        Regex::new(&format!(
            r"(?im)^{SPACE}(?:tél(?:éphone)?\.?|mobile|portable)(?:[\p{{Zs}}]+(?:professionnel|personnel|mobile|fixe))?{SPACE}[:=]{SPACE}(?<v>(?:0[1-9]|(?:\+33|0033){SPACE}(?:\(0\){SPACE})?[1-9])(?:{SEP}[0-9]{{2}}){{4}})"
        ))
        .unwrap()
    });
    WRAPPED.captures_iter(text).filter_map(|capture| {
        let value = capture.name("v")?;
        let after = text[value.end()..].trim_start_matches(|c: char| {
            (c.is_whitespace() && !matches!(c, '\r' | '\n' | '\t')) || matches!(c, '.' | '-')
        });
        (value.as_str().bytes().filter(|&b| b == b'\n').count() == 1
            && boundary(text, value.start(), value.end(), false)
            && !after.starts_with(|c: char| c.is_ascii_digit() || matches!(c, '€' | '%' | '$')))
        .then_some(Detection {
            span: ByteSpan {
                start: value.start(),
                end: value.end(),
            },
            category: Category::PhoneNumber,
            confidence: Confidence(1.0),
            source: DetectionSource::Rule,
            identity: None,
        })
    })
}

/// A short line containing only a dash can be an extraction artifact inside
/// a labelled mobile. Accept the split only before the final two digits.
pub(super) fn dash_wrapped_phone_values(text: &str) -> impl Iterator<Item = Detection> + '_ {
    static SPLIT: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(concat!(
            r"(?im)\b(?:t[ée]l(?:[ée]phone)?\.?|mobile|portable)(?:[\p{Zs}]+(?:professionnel|personnel|mobile|fixe))?",
            r"[\p{Zs}]{0,8}[:=][\p{Zs}]{0,8}",
            r"(?<v>0[1-9](?:[\p{Zs}.\-]{0,3}[0-9]{2}){3}",
            r"[\p{Zs}]{0,8}\r?\n[\p{Zs}]{0,12}[-‐‑–—][\p{Zs}]{0,12}\r?\n[\p{Zs}]{0,24}[0-9]{2})"
        )).unwrap()
    });
    SPLIT.captures_iter(text).filter_map(|capture| {
        let value = capture.name("v")?;
        let after = text[value.end()..].trim_start_matches(|c: char| {
            (c.is_whitespace() && !matches!(c, '\r' | '\n' | '\t')) || matches!(c, '.' | '-')
        });
        (boundary(text, value.start(), value.end(), false)
            && !after.starts_with(|c: char| c.is_ascii_digit() || matches!(c, '€' | '%' | '$')))
        .then_some(Detection {
            span: ByteSpan {
                start: value.start(),
                end: value.end(),
            },
            category: Category::PhoneNumber,
            confidence: Confidence(1.0),
            source: DetectionSource::Rule,
            identity: None,
        })
    })
}

/// The rule has already found a complete labelled number. A short naked
/// numeric line beyond a blank line is not part of that number.
pub(super) fn separate_phone_tail(text: &str, prefix: ByteSpan, guess_end: usize) -> bool {
    static LABEL: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)\b(?:t[ée]l(?:[ée]phone)?\.?|mobile|portable)(?:[\p{Zs}]+[\p{L}’'\-]+){0,5}[\p{Zs}]{0,8}[:=][\p{Zs}]{0,8}$").unwrap()
    });
    static TAIL: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"^[\p{Zs}]{0,8}\r?\n[\p{Zs}]{0,24}\r?\n[\p{Zs}]{0,24}[0-9]{1,4}$").unwrap()
    });
    prefix.end < guess_end
        && LABEL.is_match(
            text[..prefix.start]
                .rsplit(['\r', '\n', '\t'])
                .next()
                .unwrap_or(""),
        )
        && TAIL.is_match(&text[prefix.end..guess_end])
        && text[guess_end..]
            .split(['\r', '\n'])
            .next()
            .is_some_and(|rest| rest.trim().is_empty())
}

#[derive(Clone, Copy, Eq, Ord, PartialEq, PartialOrd)]
pub(super) enum SchoolPersonRole {
    Student,
    Teacher,
}

pub(super) fn school_person_role(before: &str) -> Option<SchoolPersonRole> {
    let last = before.rsplit(['\t', '\r', '\n']).next()?.trim();
    let label = last.strip_suffix(':')?;
    match canonical(label.trim()).as_str() {
        "élève" | "nom de l'élève" => Some(SchoolPersonRole::Student),
        "professeur principal" | "professeure principale" => Some(SchoolPersonRole::Teacher),
        _ => None,
    }
}

fn school_fields(text: &str) -> Vec<Detection> {
    static ADDRESS: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(concat!(
        r"(?imx)^[\p{Zs}]*(?:adresse(?:[\p{Zs}]+(?:postale|du[\p{Zs}]+domicile))?)",
        r"[\p{Zs}]*:[\p{Zs}]*(?<v>[0-9]{1,5}(?:[\p{Zs}]*(?:bis|ter|quater))?[\p{Zs}]+",
        r"(?:rue|avenue|boulevard|impasse|allée|chemin|route|place|quai|passage|cours)[\p{Zs}]+",
        r"[\p{L}\p{M}'’\-]+(?:[\p{Zs}]+[\p{L}\p{M}'’\-]+){0,8}?",
        r"(?:[\p{Zs}]*,[\p{Zs}]*|[\p{Zs}]*\r?\n[\p{Zs}]*|[\p{Zs}]+)",
        r"[0-9]{5}[\p{Zs}]+[\p{L}\p{M}'’\-]+(?:[\p{Zs}]+[\p{L}\p{M}'’\-]+){0,4})",
        r"[\p{Zs}]*(?:\t|\r?$)",
    )).unwrap()
    });
    static STUDENT_ID: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(concat!(
            r"(?im)(?:^|\t)[\p{Zs}]*(?:ine|(?:identifiant|matricule)(?:[\p{Zs}]+national)?",
            r"(?:[\p{Zs}]+de[\p{Zs}]+l['’]|[\p{Zs}]+)élève(?:[\p{Zs}]+\(ine\))?)",
            r"[\p{Zs}]*:[\p{Zs}]*(?<v>[a-z0-9](?:[a-z0-9._/-]{1,22})[a-z0-9])",
            r"[\p{Zs}]*(?:\t|\r?$)",
        ))
        .unwrap()
    });
    static NAME: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
        r"(?m)(?:^|\t)[\p{Zs}]*(?i:élève|nom de l['’]élève|professeur principal|professeure principale)[\p{Zs}]*:[\p{Zs}]*(?<v>[^\r\n\t:]{1,110}?)[\p{Zs}]*(?:\t|\r?$)"
    ).unwrap()
    });
    static INSTITUTION: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
        r"(?m)(?:^|\t)[\p{Zs}]*(?i:établissement(?: scolaire)?)[\p{Zs}]*:[\p{Zs}]*(?<v>(?i:école|collège|lycée|université)[\p{Zs}]+[^\r\n\t:]{2,100}?)[\p{Zs}]*(?:\t|\r?$)"
    ).unwrap()
    });
    let mut result = Vec::new();
    for (rule, category) in [
        (&*ADDRESS, Category::Address),
        (&*STUDENT_ID, Category::StudentId),
        (&*NAME, Category::Person),
        (&*INSTITUTION, Category::Organization),
    ] {
        for captures in rule.captures_iter(text) {
            let value = captures.name("v").expect("value");
            let term = value.as_str();
            let accepted = match category {
                Category::StudentId => student_id_value(term),
                Category::Person => person_name(term).is_some_and(|parts| {
                    [parts.given, parts.surname].into_iter().all(|part| {
                        part.split_whitespace().next_back().is_some_and(|word| {
                            word.starts_with(char::is_uppercase) && word.chars().count() >= 2
                        })
                    }) && !term.split_whitespace().any(|word| {
                        matches!(
                            canonical(word).as_str(),
                            "et" | "ou" | "absent" | "non" | "renseigné" | "scolarisé"
                        )
                    })
                }),
                Category::Organization => {
                    term.chars().all(|ch| {
                        ch.is_alphabetic() || ch.is_whitespace() || matches!(ch, '-' | '’' | '\'')
                    }) && term
                        .split_whitespace()
                        .skip(1)
                        .any(|word| word.starts_with(char::is_uppercase))
                }
                _ => true,
            };
            if accepted {
                result.push(Detection {
                    span: ByteSpan {
                        start: value.start(),
                        end: value.end(),
                    },
                    category,
                    confidence: Confidence(1.0),
                    source: DetectionSource::Rule,
                    identity: None,
                });
            }
        }
    }
    result
}

// A school report may print the subject as SURNAME Given above a
// standalone INE and a date of birth. Require all neighbourhood clues.
static SCHOOL_REPORT_TITLE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?im)^[\p{Zs}]*(?:livret|bulletin)[\p{Zs}]+scolaire\b").unwrap());
static SCHOOL_SUBJECT: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(concat!(
        r"(?m)^[\p{Zs}]*(?<name>(?<last>[\p{Lu}\p{M}'’\-]+(?:[\p{Zs}]+[\p{Lu}\p{M}'’\-]+){0,3})",
        r"[\p{Zs}]+(?<first>\p{Lu}[\p{L}\p{M}'’\-]{1,39}(?:[\p{Zs}]+\p{Lu}[\p{L}\p{M}'’\-]{1,39}){0,2}))",
        r"[\p{Zs}]+\([0-9][A-Z0-9]{0,4}\)[\p{Zs}]*\r?\n",
        r"[\p{Zs}]*(?<v>[0-9]{9}[A-Z]{2})[\p{Zs}]*\r?\n",
        r"[\p{Zs}]*(?i:née?[\p{Zs}]+le)[\p{Zs}]+",
        r"(?:[0-9]{1,2}[/-][0-9]{1,2}[/-][0-9]{4}|[0-9]{4}-[0-9]{2}-[0-9]{2})\b",
    )).unwrap()
});

fn school_title_near<'a>(lines: impl Iterator<Item = &'a str>) -> bool {
    lines
        .take(12)
        .any(|line| SCHOOL_REPORT_TITLE.is_match(line))
}

pub(super) struct SchoolSubject<'a> {
    pub name: &'a str,
    pub given: &'a str,
    pub surname: &'a str,
    pub start: usize,
    pub end: usize,
}

pub(super) fn school_subject(text: &str) -> Option<SchoolSubject<'_>> {
    let mut subjects = SCHOOL_SUBJECT.captures_iter(text).filter(|c| {
        let start = c.get(0).expect("whole match").start();
        school_title_near(text[..start].lines().rev())
    });
    let row = subjects.next()?;
    // Multiple headers are intentionally not resolved automatically.
    if subjects.next().is_some() {
        return None;
    }
    let full = row.name("name")?;
    if !row.name("first")?.as_str().chars().any(char::is_lowercase) {
        return None;
    }
    Some(SchoolSubject {
        name: full.as_str(),
        given: row.name("first")?.as_str(),
        surname: row.name("last")?.as_str(),
        start: full.start(),
        end: row.get(0)?.end(),
    })
}

pub(super) fn school_subject_ranges(text: &str, from: usize) -> Vec<ByteSpan> {
    static HEADING: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?im)^[\p{Zs}]*(?:suivi[\p{Zs}]+des[\p{Zs}]+acquis[\p{Zs}]+scolaires[\p{Zs}]+de[\p{Zs}]+l['’]élève|synthèse[\p{Zs}]+de[\p{Zs}]+l['’]évolution[\p{Zs}]+des[\p{Zs}]+acquis[\p{Zs}]+scolaires)\b").unwrap()
    });
    static STOP: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?im)(?:^[^\r\n]{0,130}\bappréciations[\p{Zs}]+du[\p{Zs}]+groupe[\p{Zs}]+classe\b|^[\p{Zs}]*(?:professeur[\p{Zs}]+principal|professeure[\p{Zs}]+principale|communication[\p{Zs}]+avec[\p{Zs}]+la[\p{Zs}]+famille|vie[\p{Zs}]+scolaire|date,[\p{Zs}]+nom[\p{Zs}]+et[\p{Zs}]+signature)\b)").unwrap()
    });
    let tail = &text[from..];
    let end = STOP.find(tail).map_or(tail.len(), |m| m.start());
    let mut ranges = Vec::new();
    if let Some(first) = HEADING.find(&tail[..end]) {
        ranges.push(ByteSpan {
            start: from + first.end(),
            end: from + end,
        });
    }
    ranges
}

fn school_report_ocr_fields(text: &str) -> Vec<Detection> {
    // The tight, lowercase prefix stuck to a postcode is typical OCR noise.
    // Only use this fallback in a nearby school header and keep the match
    // inside the two complete address lines.
    static NOISY_ADDRESS: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(concat!(
            r"(?m)^[\p{Zs}]*(?<v>[0-9]{1,5}(?:[\p{Zs}]*(?i:bis|ter))?[\p{Zs}]+",
            r"(?i:rue|avenue|boulevard|impasse|allée|chemin|route|place|quai|passage|cours)[\p{Zs}]+",
            r"[\p{L}\p{M}'’\-]+(?:[\p{Zs}]+[\p{L}\p{M}'’\-]+){0,7}[\p{Zs}]*\r?\n[\p{Zs}]*",
            r"\p{Ll}[\p{Ll}\p{M}]{0,7}[0-9]{5}[\p{Zs}]+",
            r"\p{Lu}[\p{Lu}\p{M}'’\-]{1,35}(?:[\p{Zs}]+\p{Lu}[\p{Lu}\p{M}'’\-]{1,35}){0,3}",
            r"(?:[\p{Zs}]+(?i:cedex)(?:[\p{Zs}]+[0-9]{1,2})?)?)[\p{Zs}]*\r?$",
        )).unwrap()
    });
    let mut result = Vec::new();
    for row in SCHOOL_SUBJECT.captures_iter(text) {
        let whole = row.get(0).expect("whole match");
        if !school_title_near(text[..whole.start()].lines().rev()) {
            continue;
        }
        for (field, category) in [("name", Category::Person), ("v", Category::StudentId)] {
            let value = row.name(field).expect("school field");
            if category == Category::Person
                && !row
                    .name("first")
                    .expect("first name")
                    .as_str()
                    .chars()
                    .any(char::is_lowercase)
            {
                continue;
            }
            result.push(Detection {
                span: ByteSpan {
                    start: value.start(),
                    end: value.end(),
                },
                category,
                confidence: Confidence(1.),
                source: DetectionSource::Rule,
                identity: None,
            });
        }
    }
    for row in NOISY_ADDRESS.captures_iter(text) {
        let whole = row.get(0).expect("whole match");
        if !text[whole.end()..]
            .lines()
            .take(16)
            .any(|line| SCHOOL_REPORT_TITLE.is_match(line))
        {
            continue;
        }
        let value = row.name("v").expect("address");
        result.push(Detection {
            span: ByteSpan {
                start: value.start(),
                end: value.end(),
            },
            category: Category::Address,
            confidence: Confidence(1.),
            source: DetectionSource::Rule,
            identity: None,
        });
    }
    result
}

fn student_id_value(value: &str) -> bool {
    (3..=24).contains(&value.len())
        && value
            .as_bytes()
            .first()
            .is_some_and(u8::is_ascii_alphanumeric)
        && value
            .as_bytes()
            .last()
            .is_some_and(u8::is_ascii_alphanumeric)
        && value.bytes().any(|byte| byte.is_ascii_digit())
        && value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'/'))
}

const ACCOUNT_INLINE: &str = r"[\p{Zs}]{0,8}";
const ACCOUNT_WRAP: &str = r"[\p{Zs}]{0,8}(?:\r?\n[\p{Zs}]{0,24})?";
fn iban_pattern(gap: &str) -> String {
    // Keep the country and check pair attached. Permit local grouping
    // inside BBAN, using only the verified national profiles below.
    let alternatives =
        IBAN_PROFILES
            .iter()
            .map(|(country, format)| {
                std::iter::once(format!("{country}[0-9]{{2}}"))
                    .chain(format.iter().flat_map(|&(count, part)| {
                        std::iter::repeat_n(part.regex().to_owned(), count)
                    }))
                    .collect::<Vec<_>>()
                    .join(gap)
            })
            .collect::<Vec<_>>()
            .join("|");
    format!("(?:{alternatives})")
}
static IBAN_INLINE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(&format!(r"(?i)(?<v>{})", iban_pattern(ACCOUNT_INLINE))).unwrap());
static IBAN_WRAPPED: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(&format!(
        r"(?i)\bIBAN(?:[\p{{Zs}}]+\p{{L}}+){{0,4}}[\p{{Zs}}]*[:=]{ACCOUNT_WRAP}(?<v>{})",
        iban_pattern(ACCOUNT_WRAP)
    ))
    .unwrap()
});

#[derive(Default)]
pub(super) struct IbanBoundaries {
    pub(super) splits: Vec<ByteSpan>,
    pub(super) malformed: Vec<ByteSpan>,
}

/// An explicitly labelled, whole overlength field with an invalid
/// national-length prefix. The added characters must be digits and horizontal
/// spaces only, bounded by the end of the field, never an amount or other
/// token. This is a mandatory neutral review, not IBAN validation.
fn bounded_malformed_iban(text: &str, field_start: usize, prefix: ByteSpan) -> Option<ByteSpan> {
    let line_prefix = text[..field_start].rsplit(['\r', '\n']).next()?;
    if !line_prefix.trim().is_empty() || text[field_start..prefix.end].contains(['\r', '\n', '\t'])
    {
        return None;
    }
    static DIGITS_AND_SPACES: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"^[0-9]*(?:[\p{Zs}]{1,8}[0-9]+)*$").unwrap());
    static HORIZONTAL_END: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[\p{Zs}]+$").unwrap());
    let rest = &text[prefix.end..];
    let tail = rest.split(['\r', '\n', ';', '\t']).next()?;
    let after_field = &rest[tail.len()..];
    // A neighbouring numeric line can be a wrapped continuation, not a
    // separate field. Never truncate that uncertain geometry.
    if let Some(next_line) = after_field
        .strip_prefix("\r\n")
        .or_else(|| after_field.strip_prefix(['\r', '\n']))
        && next_line
            .trim_start_matches(|c: char| c.is_whitespace() && !matches!(c, '\r' | '\n' | '\t'))
            .starts_with(|c: char| c.is_ascii_digit())
    {
        return None;
    }
    let tail = &tail[..HORIZONTAL_END.find(tail).map_or(tail.len(), |m| m.start())];
    if !DIGITS_AND_SPACES.is_match(tail) || !tail.bytes().any(|b| b.is_ascii_digit()) {
        return None;
    }
    let whole = ByteSpan {
        start: prefix.start,
        end: prefix.end + tail.len(),
    };
    let value = compact(whole.slice(text).ok()?);
    // Keep the existing model-identifier review length contract, and
    // require a genuine national-length overflow rather than a short token.
    if value.len() > 40
        || value.len() <= compact(prefix.slice(text).ok()?).len()
        || !super::surface::restoration_boundary(text, whole.start, whole.end)
    {
        return None;
    }
    Some(whole)
}

/// A complete national IBAN followed by an independently delimited monetary
/// value. This exception is deliberately narrower than ordinary IBAN
/// recognition: it requires the checksum, a horizontal separator, and an
/// entire, conventional number followed by an explicit currency.
pub(super) fn iban_amount_boundaries(text: &str) -> Result<IbanBoundaries, TxtError> {
    static AMOUNT: LazyLock<Regex> = LazyLock::new(|| {
        let n = r"[+-]?(?:[0-9]{1,3}(?:[\p{Zs}][0-9]{3})+|[0-9]+)(?:[,.][0-9]{1,2})?";
        let c = r"(?:€|euros?|EUR|CHF|USD|GBP|\$|£)";
        Regex::new(&format!(
            r"(?i)^[\p{{Zs}}\t]+(?:{n}[\p{{Zs}}\t]*{c}|{c}[\p{{Zs}}\t]*{n})"
        ))
        .unwrap()
    });
    static GLUED_CURRENCY: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)^(?:€|euros?|EUR|CHF|USD|GBP|\$|£)(?:$|[\p{Zs}\t0-9+.,-])").unwrap()
    });
    let amount_is_bounded = |tail: &str| {
        let Some(m) = AMOUNT.find(tail) else {
            return false;
        };
        let rest = &tail[m.end()..];
        let first = rest.chars().next();
        let boundary = first.is_none_or(|c| c.is_whitespace() || ".;,:!?()".contains(c));
        // A numeric continuation (including another decimal digit after
        // punctuation) is not proof of an entire monetary token.
        let after =
            rest.trim_start_matches(|c: char| c.is_whitespace() && !matches!(c, '\r' | '\n'));
        boundary
            && !after.starts_with(|c: char| c.is_ascii_digit())
            && !rest
                .strip_prefix(['.', ','])
                .is_some_and(|t| t.starts_with(|c: char| c.is_ascii_digit()))
    };
    let mut result = IbanBoundaries::default();
    let lexical_amounts = std::cell::OnceCell::<Vec<ByteSpan>>::new();
    for (pattern, explicit) in [(&*IBAN_WRAPPED, true), (&*IBAN_INLINE, false)] {
        for captures in pattern.captures_iter(text) {
            let item = captures.name("v").unwrap();
            let span = ByteSpan {
                start: item.start(),
                end: item.end(),
            };
            // Same candidate geometry and normalisation as account_identifiers.
            let value = compact(item.as_str()).to_ascii_uppercase();
            let checksum = valid_iban(&value);
            let tail = &text[item.end()..];
            let after_space = tail.trim_start_matches(|c: char| {
                c.is_whitespace() && !matches!(c, '\r' | '\n' | '\t')
            });
            let continues_digits = after_space.starts_with(|c: char| c.is_ascii_digit());
            let monetary = amount_is_bounded(tail);
            let glued = GLUED_CURRENCY.is_match(tail)
                || tail
                    .strip_prefix(['.', ',', '-', '+'])
                    .is_some_and(|rest| rest.starts_with(|c: char| c.is_ascii_digit()));
            // A currency immediately after the final IBAN group may be
            // merely an account-currency suffix. If the monetary recognizer
            // actually overlaps the IBAN but there is no separate amount,
            // that is an unresolved conflict, not permission to release it.
            let lexical_conflict = (monetary || GLUED_CURRENCY.is_match(after_space))
                && lexical_amounts
                    .get_or_init(|| super::protected::monetary_spans(text).collect())
                    .iter()
                    .any(|m| m.start < span.end && span.start < m.end);
            if !continues_digits && !monetary && !glued && !lexical_conflict {
                continue;
            }
            // Unlabelled prefixes require a checksum and a genuine left
            // boundary; do not reinterpret a substring of a reference code.
            let left_connected = text[..span.start].chars().next_back().is_some_and(|c| {
                super::surface::word(c) || super::surface::name_hyphen(c) || matches!(c, '\'' | '’')
            });
            if !explicit && (!checksum || left_connected) {
                continue;
            }
            let certain = checksum
                && boundary(text, span.start, span.end, true)
                && text[captures.get(0).unwrap().start()..span.end]
                    .bytes()
                    .filter(|&b| b == b'\n')
                    .count()
                    <= 1
                && monetary;
            if certain {
                result.splits.push(span);
            } else if explicit
                && !checksum
                && continues_digits
                && !monetary
                && !glued
                && !lexical_conflict
                && let Some(whole) =
                    bounded_malformed_iban(text, captures.get(0).unwrap().start(), span)
                && !lexical_amounts
                    .get_or_init(|| super::protected::monetary_spans(text).collect())
                    .iter()
                    .any(|m| m.start < whole.end && whole.start < m.end)
            {
                result.malformed.push(whole);
            } else if lexical_conflict
                || glued
                || continues_digits
                || (explicit && !tail.starts_with('\t'))
            {
                // Do not truncate a questionable numeric continuation of an
                // explicit field or a checksum-valid, bounded IBAN prefix.
                return Err(TxtError::UnmaskedCritical);
            }
        }
    }
    result.splits.sort_unstable();
    result.splits.dedup();
    result.malformed.sort_unstable();
    result.malformed.dedup();
    Ok(result)
}

/// Social security numbers by their own writing: those a label or their key
/// proves, and those which only have the usual shape.
fn social_numbers(text: &str) -> (Vec<ByteSpan>, Vec<ByteSpan>) {
    const GAP: &str = r"(?:[\p{Zs}]{0,3}|[\p{Zs}]{0,2}[-\x{2010}\x{2011}][\p{Zs}]{0,2})";
    fn number() -> String {
        format!(
            r"[1-8]{GAP}[0-9]{{2}}{GAP}[0-9]{{2}}{GAP}(?:2[AB]|[0-9]{{2}}){GAP}[0-9]{{3}}{GAP}[0-9]{{3}}"
        )
    }
    // The labels as an OCR reads them: 0 for O, 1 or l for I, no accent, no
    // space.
    static LABELLED: LazyLock<Regex> = LazyLock::new(|| {
        const LABEL: &str = concat!(
            r"(?:\bN[I1L]R\b",
            r"|\bs[eé3]cur[i1l|][t7][eé3][\p{Zs}]{0,4}s[o0]c[i1l|]a[l1i|]e?",
            r"|\bs[eé3]cu\b\.?",
            r"|(?:n[°ºo]\.?|num[eé]ro)[\p{Zs}]{0,3}S\.?[\p{Zs}]{0,2}S\b\.?)",
        );
        Regex::new(&format!(
            concat!(
                r"(?i){}(?:[\p{{Zs}}]+\([^()\r\n\t]{{1,100}}\))?",
                r"(?:[\p{{Zs}}]{{0,4}}(?:n[°ºo]\.?|num[eé]ro))?",
                // A few words of a longer label, up to its colon.
                r"(?:(?:[\p{{Zs}}]+\p{{L}}+){{1,4}}[\p{{Zs}}]{{0,4}}[:=])?",
                r"[\p{{Zs}}]{{0,8}}[:=./–—-]?[\p{{Zs}}]{{0,8}}(?:\r?\n[\p{{Zs}}]{{0,24}})?",
                r"(?<v>{})"
            ),
            LABEL,
            number()
        ))
        .expect("static labelled social security number")
    });
    static KEY: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)^(?:(?:[\p{Zs}]{0,3}|[\p{Zs}]{0,2}[-\x{2010}\x{2011}][\p{Zs}]{0,2})|[\p{Zs}]{0,3}/[\p{Zs}]{0,3})[0-9]{2}").expect("static key")
    });
    static KEYED: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(&format!(
            r"(?i)(?<v>{}(?:{GAP}|[\p{{Zs}}]{{0,3}}/[\p{{Zs}}]{{0,3}})[0-9]{{2}})",
            number()
        ))
        .expect("static keyed social security number")
    });
    // Never a part of a longer number, nor the digits of an amount.
    let ends = |end: usize| {
        let mut rest = text[end..].chars();
        match rest.next() {
            Some(c) if c.is_ascii_digit() => false,
            Some(',' | '.') => !rest.next().is_some_and(|c| c.is_ascii_digit()),
            _ => true,
        }
    };
    let starts = |start: usize| {
        let mut before = text[..start].chars().rev();
        match before.next() {
            Some(c) if c.is_ascii_digit() => false,
            Some(',' | '.') => !before.next().is_some_and(|c| c.is_ascii_digit()),
            _ => true,
        }
    };
    let mut certain = Vec::new();
    let mut doubtful = Vec::new();
    for found in LABELLED.captures_iter(text) {
        let value = found.name("v").expect("value");
        let keyed = KEY
            .find(&text[value.end()..])
            .map(|k| value.end() + k.end())
            .filter(|&end| ends(end));
        if let Some(end) = keyed.or(Some(value.end()).filter(|&end| ends(end))) {
            certain.push(ByteSpan {
                start: value.start(),
                end,
            });
        }
    }
    // Every place a number may start at: a right key is enough, whatever
    // precedes or follows on the line.
    let mut shaped = Vec::new();
    let mut at = 0;
    while let Some(found) = KEYED.find_at(text, at) {
        let span = ByteSpan {
            start: found.start(),
            end: found.end(),
        };
        at = span.start + 1;
        if !starts(span.start) || !ends(span.end) {
            continue;
        }
        let digits: String = found
            .as_str()
            .chars()
            .filter(char::is_ascii_alphanumeric)
            .collect::<String>()
            .to_ascii_uppercase();
        if valid_nir(&digits) {
            certain.push(span);
        } else if usual_nir_shape(&digits) {
            shaped.push(span);
        }
    }
    certain.sort_unstable();
    certain.dedup_by(|later, first| later.start < first.end);
    for span in shaped {
        let meets = |d: &ByteSpan| d.start < span.end && span.start < d.end;
        if !certain.iter().any(meets) && !doubtful.iter().any(meets) {
            doubtful.push(span);
        }
    }
    (certain, doubtful)
}

/// The number of a trade register, written without the word which announces it.
fn register_numbers(text: &str) -> impl Iterator<Item = ByteSpan> + '_ {
    static REGISTER: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(concat!(
            r"\b(?:RCS|R\.C\.S\.)[\p{Zs}]+(?:de[\p{Zs}]+|d['’])?",
            // The city: capitalized words and their particles, nothing else.
            r"\p{Lu}[\p{L}\p{M}'’\-]*",
            r"(?:[\p{Zs}]+(?:\p{Lu}[\p{L}\p{M}'’\-]*|de|en|sur|sous|les|lez|la|le)){0,3}?",
            r"[\p{Zs}]+(?:[AB][\p{Zs}]+)?",
            r"(?<v>[0-9]{3}(?:[\x20\x{a0}\x{202f}]?[0-9]{3}){2})(?:$|[^0-9])",
        ))
        .expect("static trade register number")
    });
    REGISTER
        .captures_iter(text)
        .filter_map(|found| found.name("v"))
        .map(|value| ByteSpan {
            start: value.start(),
            end: value.end(),
        })
}

#[cfg(feature = "nominal-dictionary")]
/// A staff number after its label, wherever that value is written. An OCR
/// glues cells: a label may follow a number, and a value the next label. A
/// replacement is read back only between word boundaries, so a value glued to a
/// word goes with its whole block, under a neutral mask.
fn staff_numbers(text: &str) -> Vec<(ByteSpan, Category)> {
    const LABEL: &str = concat!(
        r"(?:matricule|personal[\p{Zs}]{0,3}number|corporate[\p{Zs}]{0,3}id",
        r"|n[°ºo]\.?[\p{Zs}]{0,3}salari[eé])",
    );
    static STAFF: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(&format!(
            concat!(
                r"(?i)(?:^|[^\p{{L}}]){}[\p{{Zs}}]{{0,4}}[:=#.]?[\p{{Zs}}]{{0,4}}",
                r"(?P<v>[A-Z0-9](?:[A-Z0-9._/-]{{0,22}}[A-Z0-9])?)",
            ),
            LABEL
        ))
        .expect("static staff number")
    });
    static GLUED: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(&format!("(?i){LABEL}")).expect("static staff label"));
    let mut labelled = Vec::new();
    let mut at = 0;
    while let Some(found) = STAFF.captures_at(text, at) {
        let value = found.name("v").expect("value");
        // The next label is no part of the value, and may carry one itself.
        let end = GLUED
            .find_at(text, value.start())
            .map_or(value.end(), |next| next.start().min(value.end()));
        let written = &text[value.start()..end];
        let rest = &text[end..];
        if written.bytes().filter(u8::is_ascii_digit).count() >= 4
            // Not the whole part of an amount.
            && !(rest.starts_with(',') && rest[1..].starts_with(|c: char| c.is_ascii_digit()))
        {
            labelled.push(ByteSpan {
                start: value.start(),
                end,
            });
        }
        // The next label may follow the value with nothing between them.
        at = (end - 1).max(value.start() + 1);
    }
    let mut places = labelled.clone();
    for span in &labelled {
        let value = &text[span.start..span.end];
        places.extend(
            text.match_indices(value)
                .map(|(start, value)| ByteSpan {
                    start,
                    end: start + value.len(),
                })
                .filter(|other| {
                    let joined = |c: char| c.is_alphanumeric();
                    !text[..other.start].ends_with(joined) && !text[other.end..].starts_with(joined)
                }),
        );
    }
    let word = |c: char| c.is_alphanumeric() || c == '_';
    let mut places: Vec<(ByteSpan, Category)> = places
        .into_iter()
        .map(|span| {
            let before = text[..span.start].trim_end_matches(word).len();
            let after = text.len() - text[span.end..].trim_start_matches(word).len();
            if before == span.start && after == span.end {
                (span, Category::EmployeeId)
            } else {
                let block = ByteSpan {
                    start: before,
                    end: after,
                };
                (block, Category::SensitiveData)
            }
        })
        .collect();
    places.sort_unstable();
    places.dedup_by(|later, first| later.0.start < first.0.end);
    places
}

/// What has the shape of an identifier without the proof of one, where nothing
/// else is found: each is a question, which the user may answer by keeping it.
#[cfg(feature = "nominal-dictionary")]
pub(super) fn doubtful_identifiers(text: &str, found: &[Detection]) -> Vec<Detection> {
    let register = register_numbers(text)
        .filter(|span| !luhn_digits(&text[span.start..span.end]))
        .map(|span| (span, Category::Siren));
    let mut asked: Vec<Detection> = Vec::new();
    for (span, category) in social_numbers(text)
        .1
        .into_iter()
        .map(|span| (span, Category::Nir))
        .chain(register)
        .chain(staff_numbers(text))
    {
        let meets = |d: &Detection| d.span.start < span.end && span.start < d.span.end;
        if !found.iter().any(meets) && !asked.iter().any(meets) {
            asked.push(Detection {
                span,
                category,
                confidence: Confidence(0.0),
                source: DetectionSource::Rule,
                identity: None,
            });
        }
    }
    asked.sort_by_key(Detection::span);
    asked
}

fn luhn_digits(value: &str) -> bool {
    luhn(value.bytes().filter(u8::is_ascii_digit))
}

/// Deterministic account and personal identifier candidates. A checksum can
/// confirm a format, but its failure does not make an otherwise unmistakable
/// identifier public. Only high-specificity shapes bypass the manual queue.
pub(super) fn account_identifiers(
    text: &str,
    iban: &IbanBoundaries,
) -> (Vec<Detection>, Vec<Detection>) {
    // Tabs separate projected PDF cells. Never consume a tab, blank line or
    // unbounded indentation as part of a candidate.
    const INLINE: &str = r"[\p{Zs}]{0,8}";
    const WRAP: &str = r"[\p{Zs}]{0,8}(?:\r?\n[\p{Zs}]{0,24})?";
    fn nir(gap: &str) -> String {
        format!(
            r"[1-8]{gap}[0-9]{{2}}{gap}[0-9]{{2}}{gap}(?:2[AB]|[0-9]{{2}}){gap}[0-9]{{3}}{gap}[0-9]{{3}}{gap}[0-9]{{2}}"
        )
    }
    static NIR_FIELD: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(&format!(
            r"(?i)\b(?:NIR|(?:n[°º]|numéro)[\p{{Zs}}]+(?:de[\p{{Zs}}]+)?sécurité[\p{{Zs}}]+sociale)(?:[\p{{Zs}}]+\([^()\r\n\t]{{1,100}}\))?(?:[\p{{Zs}}]{{0,8}}[:=]{WRAP}|[\p{{Zs}}]{{1,8}})(?<v>{})",
            nir(WRAP)
        )).unwrap()
    });
    static NIR_INLINE: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(&format!(r"(?i)(?<v>{})", nir(INLINE))).unwrap());
    static CREDIT_CARD_FIELD: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)\b(?:numéro[\p{Zs}]+de[\p{Zs}]+)?carte[\p{Zs}]+(?:bancaire|de[\p{Zs}]+crédit|de[\p{Zs}]+débit)[\p{Zs}]*[:=][\p{Zs}]*(?<v>[3-6][0-9]{3}(?:[\p{Zs}-]?[0-9]{4}){3})").unwrap()
    });

    static PASSPORT_FIELD: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)\b(?:numéro|n[°º])[\p{Zs}]+(?:de[\p{Zs}]+)?passeport(?<q>(?:[\p{Zs}]+\p{L}+){0,4})[\p{Zs}]*[:=][\p{Zs}]*(?<v>[0-9]{2}[A-Z]{2}[0-9]{5}|[A-Z]{2}[0-9]{7})").unwrap()
    });

    let mut automatic = Vec::new();
    let mut pending = Vec::new();
    let mut seen_nirs = std::collections::BTreeSet::new();
    for (category, pattern, explicit) in [
        (Category::Nir, &*NIR_FIELD, true),
        (Category::Nir, &*NIR_INLINE, false),
        (Category::Iban, &*IBAN_WRAPPED, true),
        (Category::Iban, &*IBAN_INLINE, false),
        (Category::CreditCard, &*CREDIT_CARD_FIELD, true),
        (Category::Passport, &*PASSPORT_FIELD, true),
    ] {
        for captures in pattern.captures_iter(text) {
            let item = captures.name("v").unwrap();
            let raw = item.as_str();
            let field_start = captures.get(0).unwrap().start();
            if !boundary(
                text,
                item.start(),
                item.end(),
                matches!(
                    category,
                    Category::Iban | Category::CreditCard | Category::Passport
                ),
            ) || text[field_start..item.end()]
                .bytes()
                .filter(|&b| b == b'\n')
                .count()
                > 1
            {
                continue;
            }
            let value = compact(raw).to_ascii_uppercase();
            let follows_digits = text[item.end()..]
                .trim_start_matches(|c: char| c.is_whitespace() && !matches!(c, '\r' | '\n' | '\t'))
                .starts_with(|c: char| c.is_ascii_digit());
            let card_has_more_digits = category == Category::CreditCard
                && text[item.end()..]
                    .trim_start_matches(|c: char| {
                        (c.is_whitespace() && !matches!(c, '\r' | '\n' | '\t')) || c == '-'
                    })
                    .starts_with(|c: char| c.is_ascii_digit());
            let proven_split = category == Category::Iban
                && iban
                    .splits
                    .binary_search(&ByteSpan {
                        start: item.start(),
                        end: item.end(),
                    })
                    .is_ok();
            if (follows_digits && !proven_split) || card_has_more_digits {
                continue;
            }
            let confident = match category {
                Category::Nir => {
                    if explicit {
                        seen_nirs.insert(value.clone());
                    } else if !seen_nirs.contains(&value) {
                        continue;
                    }
                    // An explicit NIR field (or the exact value repeated from
                    // one) and a plausible ordinary month can carry more
                    // evidence than an erroneous check key. Unusual month
                    // codes still need a valid checksum or manual review.
                    valid_nir(&value) || usual_nir_shape(&value)
                }
                Category::Iban if french_iban_shape(&value) || valid_iban(&value) => true,
                Category::Iban if registry_iban_shape(&value) && explicit => false,
                Category::CreditCard => true,
                Category::Passport => {
                    // This is a typed field, not a declaration that these
                    // shapes are a universal passport format. A compound label
                    // (« passeport ou référence ») does not identify a type.
                    let qualifiers = captures.name("q").unwrap().as_str();
                    if qualifiers
                        .split_whitespace()
                        .map(str::to_lowercase)
                        .any(|word| {
                            matches!(
                                word.as_str(),
                                "ou" | "et" | "référence" | "références" | "facture" | "dossier"
                            )
                        })
                    {
                        continue;
                    }
                    true
                }

                _ => continue,
            };
            let target = if confident {
                &mut automatic
            } else {
                &mut pending
            };
            target.push(Detection {
                span: ByteSpan {
                    start: item.start(),
                    end: item.end(),
                },
                category,
                confidence: Confidence(1.0),
                source: DetectionSource::Rule,
                identity: None,
            });
        }
    }
    let direct = super::critical_fields::detect(text);
    // When the new typed rule can prove a larger complete span, do not
    // reserve a shorter legacy span (or unnecessary review) inside it.
    let mut coverage = std::collections::BTreeMap::<Category, Vec<(usize, usize)>>::new();
    for new in &direct {
        coverage
            .entry(new.category)
            .or_default()
            .push((new.span.start, new.span.end));
    }
    for spans in coverage.values_mut() {
        spans.sort_unstable();
        let mut furthest = 0;
        for (_, end) in spans.iter_mut() {
            furthest = furthest.max(*end);
            *end = furthest;
        }
    }
    let covers = |item: &Detection| {
        coverage.get(&item.category).is_some_and(|spans| {
            let i = spans.partition_point(|(start, _)| *start <= item.span.start);
            i > 0 && spans[i - 1].1 >= item.span.end
        })
    };
    automatic.retain(|item| !covers(item));
    pending.retain(|item| !covers(item));
    automatic.extend(direct);
    for span in social_numbers(text).0 {
        let within = |d: &Detection| span.start <= d.span.start && d.span.end <= span.end;
        let meets = |d: &Detection| d.span.start < span.end && span.start < d.span.end;
        // It takes the place of a shorter reading of the same number only.
        if automatic
            .iter()
            .chain(&pending)
            .any(|d| meets(d) && !(d.category == Category::Nir && within(d) && d.span != span))
        {
            continue;
        }
        automatic.retain(|d| !meets(d));
        pending.retain(|d| !meets(d));
        automatic.push(Detection {
            span,
            category: Category::Nir,
            confidence: Confidence(1.0),
            source: DetectionSource::Rule,
            identity: None,
        });
    }
    pending.extend(iban.malformed.iter().map(|&span| Detection {
        span,
        category: Category::SensitiveData,
        confidence: Confidence(0.0),
        source: DetectionSource::Rule,
        identity: None,
    }));
    for items in [&mut automatic, &mut pending] {
        items.sort_by_key(|item| (item.span, item.category));
        items.dedup_by_key(|item| (item.span, item.category));
    }
    (automatic, pending)
}

#[cfg(feature = "nominal-dictionary")]
/// Whether `value` is, by its form or its check key alone, an e-mail address,
/// a French phone number, an IBAN, a NIR, a card number or a SIRET: written
/// without its field name, no rule finds some of them.
pub(super) fn keyed(value: &str) -> bool {
    static EMAIL: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"[^\s@]+@[^\s@]+\.\p{L}{2,}").expect("valid e-mail form"));
    static PHONE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?:\+33|0033|\b0)[\p{Zs}.\-]?[1-9](?:[\p{Zs}.\-]?[0-9]{2}){4}\b")
            .expect("valid phone form")
    });
    static NUMBER: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"[0-9](?:[\p{Zs}.\-]?(?:2[AB]|[0-9]))+").expect("valid number form")
    });
    let compact =
        |found: &str| -> String { found.chars().filter(char::is_ascii_alphanumeric).collect() };
    EMAIL.is_match(value)
        || PHONE.is_match(value)
        || valid_iban(&compact(value).to_ascii_uppercase())
        || NUMBER.find_iter(value).any(|found| {
            let number = compact(found.as_str());
            (number.len() == 15 && valid_nir(&number))
                || ((13..=19).contains(&number.len())
                    && number.bytes().all(|b| b.is_ascii_digit())
                    && luhn_digits(&number))
        })
}

pub(super) fn valid_nir(compact: &str) -> bool {
    let Some((number, key)) = compact.split_at_checked(13) else {
        return false;
    };
    let number = number.replace("2A", "19").replace("2B", "18");
    number
        .parse::<u64>()
        .is_ok_and(|n| key.parse::<u64>() == Ok(97 - n % 97))
}

pub(super) fn usual_nir_shape(value: &str) -> bool {
    matches!(value.as_bytes().first(), Some(b'1' | b'2'))
        && value
            .get(3..5)
            .and_then(|month| month.parse::<u8>().ok())
            .is_some_and(|month| (1..=12).contains(&month))
}

#[derive(Clone, Copy)]
enum BbanPart {
    Digits,
    Letters,
    Alphanumeric,
}

impl BbanPart {
    fn regex(self) -> &'static str {
        match self {
            Self::Digits => "[0-9]",
            Self::Letters => "[A-Z]",
            Self::Alphanumeric => "[A-Z0-9]",
        }
    }

    fn accepts(self, byte: &u8) -> bool {
        match self {
            Self::Digits => byte.is_ascii_digit(),
            Self::Letters => byte.is_ascii_alphabetic(),
            Self::Alphanumeric => byte.is_ascii_alphanumeric(),
        }
    }
}

use BbanPart::{Alphanumeric, Digits, Letters};

type IbanProfile = (&'static str, &'static [(usize, BbanPart)]);
// Supported national profiles, not an exhaustive registry. See SWIFT ISO
// 13616 IBAN registry: https://www.swift.com/swift-resource/9606/download?language=en
const IBAN_PROFILES: &[IbanProfile] = &[
    ("FR", &[(10, Digits), (11, Alphanumeric), (2, Digits)]),
    ("BE", &[(12, Digits)]),
    ("DE", &[(18, Digits)]),
    ("ES", &[(20, Digits)]),
    ("GB", &[(4, Letters), (14, Digits)]),
    ("IE", &[(4, Letters), (14, Digits)]),
    ("IT", &[(1, Letters), (10, Digits), (12, Alphanumeric)]),
    ("NL", &[(4, Letters), (10, Digits)]),
];

fn registry_iban_shape(value: &str) -> bool {
    let Some((head, mut bban)) = value.as_bytes().split_at_checked(4) else {
        return false;
    };
    if !head[2..].iter().all(u8::is_ascii_digit) {
        return false;
    }
    let Some((_, profile)) = IBAN_PROFILES
        .iter()
        .find(|(code, _)| head[..2].eq_ignore_ascii_case(code.as_bytes()))
    else {
        return false;
    };
    for &(length, part) in *profile {
        let Some((chunk, rest)) = bban.split_at_checked(length) else {
            return false;
        };
        if !chunk.iter().all(|byte| part.accepts(byte)) {
            return false;
        }
        bban = rest;
    }
    bban.is_empty()
}

fn french_iban_shape(value: &str) -> bool {
    value
        .as_bytes()
        .get(..2)
        .is_some_and(|code| code.eq_ignore_ascii_case(b"FR"))
        && registry_iban_shape(value)
}

fn valid(category: Category, value: &str, before: &str, after: &str) -> bool {
    match category {
        Category::Siren => siren_value_end(after) && luhn(value.bytes().filter(u8::is_ascii_digit)),
        Category::Siret => luhn(value.bytes().filter(u8::is_ascii_digit)),
        Category::Date => {
            birth_context_is_personal(before)
                && date_value_end(after)
                && ParsedDate::parse(value).is_some()
        }
        Category::PhoneNumber => {
            // Avoid compact stock references. Explicit international prefixes and grouped numbers
            // carry evidence independently of field labels.
            static PHONE_CUE: LazyLock<Regex> = LazyLock::new(|| {
                Regex::new(
                r"(?i)(?:tél(?:éphone)?\.?|mobile|portable|joignable(?:s)?[ \t]+au|appeler(?:[ \t]+au)?|rappeler(?:[ \t]+au)?|au)[ :\t=]*$"
            ).unwrap()
            });
            value.starts_with("+33")
                || value.starts_with("0033")
                || value.bytes().any(|b| !b.is_ascii_digit())
                || PHONE_CUE.is_match(before.rsplit(['\n', '\r']).next().unwrap_or(before))
                || table_column(before, |header| {
                    header.starts_with("téléphone") || header.starts_with("portable")
                })
        }
        Category::LicensePlate => {
            static CUE: LazyLock<Regex> = LazyLock::new(|| {
                Regex::new(
                    r"(?i)\b(?:immatriculation|plaque|immatriculé(?:e|s)?)(?:[ \t]+[\p{L}’']+){0,6}[ \t]*[:=][ \t]*$",
                )
                .unwrap()
            });
            static INLINE_PLATE: LazyLock<Regex> =
                LazyLock::new(|| Regex::new(r"(?i)\bimmatriculé(?:e|s)?[\p{Zs}]+$").unwrap());
            INLINE_PLATE.is_match(before.rsplit(['\n', '\r']).next().unwrap_or(before))
                || CUE.is_match(before.rsplit(['\n', '\r']).next().unwrap_or(before))
                || table_column(before, |header| {
                    matches!(header, "plaque" | "immatriculation")
                })
        }
        Category::EmployeeId => value.bytes().any(|b| b.is_ascii_digit()),
        Category::Username => {
            let explicit_field = before
                .rsplit(['\n', '\r', '.', ';'])
                .next()
                .unwrap_or(before)
                .to_lowercase();
            !after.starts_with('@')
                && !after.starts_with('/')
                && (value.contains(['.', '_', '-'])
                    || value.bytes().any(|b| b.is_ascii_digit())
                    || !explicit_field.contains("utilisez"))
        }
        _ => true,
    }
}

// A period ending a sentence is allowed, but not another numeric component.
fn date_value_end(after: &str) -> bool {
    after
        .strip_prefix(['/', '-', '.'])
        .is_none_or(|tail| !tail.starts_with(char::is_numeric))
}

// No prefix of a longer grouped ID may seed or receive a SIREN replacement.
fn siren_value_end(after: &str) -> bool {
    const SPACES: [char; 3] = [' ', '\u{a0}', '\u{202f}'];
    let tail = after.trim_start_matches(SPACES);
    !tail.starts_with(char::is_numeric)
        && !tail.strip_prefix(['-', '.', '/']).is_some_and(|next| {
            next.trim_start_matches(SPACES)
                .starts_with(char::is_numeric)
        })
        && !tail
            .strip_prefix(',')
            .is_some_and(|next| next.starts_with(char::is_numeric))
}

// An exact repeat can be useful but cannot override a nearby business label.
// Deterministically bound field values are still detected independently.
pub(super) fn contextual_repeat_allowed(category: Category, before: &str, after: &str) -> bool {
    static BUSINESS_DATE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(concat!(
            r"(?ix)\b(?:embauche|embauché[e]?|licenciement|licencié[e]?|ancienneté|",
            r"échéance|audience|jugement|ordonnance|arrêt|décision|signature|signé[e]?|",
            r"contrat|facture|facturation|prise[\p{Zs}]+d['’]effet|réception|dépôt|réunion)",
            r"(?:[\p{Zs}]+[\p{L}\p{M}'’\-]{1,24}){0,5}[\p{Zs}\t:=-]*$",
        ))
        .unwrap()
    });
    static BUSINESS_NUMBER: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(concat!(
            r"(?ix)\b(?:facture|commande|dossier|montant|référence|cote|inventaire|stock)",
            r"(?:[\p{Zs}]+[\p{L}\p{M}'’\-º°]{1,24}){0,6}[\p{Zs}\t:=-]*$",
        ))
        .unwrap()
    });
    let field = before
        .rsplit(['\r', '\n', ';', '|', '\t'])
        .next()
        .unwrap_or(before);
    match category {
        Category::Date => {
            date_value_end(after)
                && birth_context_is_personal(field)
                && !BUSINESS_DATE.is_match(field)
        }
        Category::Siren => siren_value_end(after) && !BUSINESS_NUMBER.is_match(field),
        _ => true,
    }
}

// Birth verbs also describe an organization's founding. Exclude an explicit
// organizational or project subject without weakening the exact field labels.
fn birth_context_is_personal(before: &str) -> bool {
    static ORGANIZATION_BIRTH: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(concat!(
            r"(?ix)(?:^|[.;:|])[\p{Zs}\t]*",
            r"(?:l['’](?:entreprise|association|organisation|institution)|",
            r"(?:la|une)[\p{Zs}]+(?:société|structure|compagnie)|",
            r"(?:le|un)[\p{Zs}]+(?:groupe|projet|service|dispositif))",
            r"(?:[\p{Zs}]+[\p{L}\p{M}'’\-]{1,30}){0,5}[\p{Zs}]+(?:est|était|fut)[\p{Zs}]+",
            r"n(?:é|e\p{M}?)(?:e|\(e\)|[·.]e)?[\p{Zs}]+le[\p{Zs}\t:]*$",
        ))
        .unwrap()
    });
    let line = before.rsplit(['\n', '\r']).next().unwrap_or(before);
    !ORGANIZATION_BIRTH.is_match(line)
}

pub(super) fn luhn(digits: impl DoubleEndedIterator<Item = u8>) -> bool {
    digits
        .rev()
        .enumerate()
        .map(|(i, digit)| {
            let n = (digit - b'0') * (if i % 2 == 0 { 1 } else { 2 });
            u32::from(n / 10 + n % 10)
        })
        .sum::<u32>()
        % 10
        == 0
}

pub(super) fn parse_date(value: &str) -> Option<Date> {
    if let Some((year, month, day)) = iso_date_fields(value) {
        return Date::from_calendar_date(
            year.parse().ok().filter(|year| (1..=9999).contains(year))?,
            Month::try_from(month.parse::<u8>().ok()?).ok()?,
            day.parse().ok()?,
        )
        .ok();
    }
    let mut fields = value
        .split(|c: char| c.is_whitespace() || matches!(c, '/' | '-'))
        .filter(|field| !field.is_empty());
    let day = fields.next()?.parse().ok()?;
    let month = fields.next()?;
    let number = month.parse().ok().or_else(|| {
        MONTHS
            .iter()
            .position(|name| *name == month.to_lowercase())
            .map(|i| (i + 1) as u8)
    })?;
    let year = fields.next()?.parse().ok()?;
    if fields.next().is_some() || !(1..=9999).contains(&year) {
        return None;
    }
    Date::from_calendar_date(year, Month::try_from(number).ok()?, day).ok()
}

pub(super) fn iso_date_fields(value: &str) -> Option<(&str, &str, &str)> {
    let (year, tail) = value.split_once('-')?;
    let (month, day) = tail.split_once('-')?;
    (year.len() == 4
        && month.len() == 2
        && day.len() == 2
        && [year, month, day]
            .into_iter()
            .all(|field| field.bytes().all(|b| b.is_ascii_digit())))
    .then_some((year, month, day))
}

fn typed_table_values(text: &str) -> Vec<Detection> {
    static PLATE: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?i)^[A-Z]{2}-[0-9]{3}-[A-Z]{2}$").unwrap());
    fn title_words(value: &str) -> bool {
        let terms: Vec<_> = value.split_whitespace().collect();
        !terms.is_empty()
            && terms.len() <= 7
            && value.len() <= 120
            && terms[0].starts_with(char::is_uppercase)
            && terms.iter().all(|term| {
                matches!(
                    *term,
                    "&" | "de" | "des" | "du" | "la" | "le" | "les" | "et"
                ) || (term.starts_with(char::is_uppercase)
                    && term
                        .chars()
                        .all(|c| c.is_alphabetic() || matches!(c, '-' | '’' | '\'' | '.')))
            })
    }
    let mut columns = Vec::<Option<Category>>::new();
    let mut result = Vec::new();
    let mut row_start = 0;
    for line in text.split_inclusive('\n') {
        let start = row_start;
        row_start += line.len();
        let row = line.trim_end_matches(['\r', '\n']);
        if !row.contains('\t') {
            columns.clear();
            continue;
        }
        let header = tabular_header_labels(row);
        if !header.is_empty() {
            columns = row
                .split('\t')
                .map(|cell| match canonical(cell.trim()).as_str() {
                    "ville"
                    | "ville de rattachement"
                    | "commune"
                    | "localité"
                    | "zone d'intervention" => Some(Category::Location),
                    "plaque" | "immatriculation" | "plaque d'immatriculation" => {
                        Some(Category::LicensePlate)
                    }
                    "organisation" | "entreprise" | "entreprise de transport" | "société" => {
                        Some(Category::Organization)
                    }
                    "nom complet" | "conducteur" => Some(Category::Person),
                    "ine"
                    | "identifiant élève"
                    | "identifiant national élève"
                    | "identifiant national de l'élève" => Some(Category::StudentId),
                    _ => None,
                })
                .collect();
            continue;
        }
        if columns.len() != row.split('\t').count() {
            columns.clear();
            continue;
        }
        let mut cell_start = start;
        for (cell, kind) in row.split('\t').zip(&columns) {
            let start = cell_start;
            cell_start += cell.len() + 1;
            let Some(category) = *kind else { continue };
            let mut part_start = start;
            let separator = if category == Category::Location {
                '/'
            } else {
                '\0'
            };
            for part in cell.split(separator) {
                let left = part_start + part.len() - part.trim_start().len();
                part_start += part.len() + separator.len_utf8();
                let value = part.trim();
                let accepted = match category {
                    Category::LicensePlate => PLATE.is_match(value),
                    Category::StudentId => student_id_value(value),
                    Category::Location => title_words(value),
                    Category::Person => title_words(value) && person_name(value).is_some(),
                    Category::Organization => {
                        title_words(value) && value.split_whitespace().count() >= 2
                    }
                    _ => false,
                };
                if accepted {
                    result.push(Detection {
                        span: ByteSpan {
                            start: left,
                            end: left + value.len(),
                        },
                        category,
                        confidence: Confidence(1.0),
                        source: DetectionSource::Rule,
                        identity: None,
                    });
                }
            }
        }
    }
    result
}

fn table_column(before: &str, matches_header: impl Fn(&str) -> bool) -> bool {
    let mut lines = before.rsplit('\n');
    let field = lines.next().unwrap_or_default();
    let field = field.trim_start();
    if !field.starts_with('|') {
        return false;
    }
    let column = field.bytes().filter(|&byte| byte == b'|').count();
    lines
        .take_while(|line| line.trim_start().starts_with('|'))
        .any(|line| {
            line.trim_start()
                .split('|')
                .nth(column)
                .is_some_and(|header| matches_header(&header.trim().to_lowercase()))
        })
}

#[derive(Clone, Copy)]
pub(super) enum ModelValidation {
    Accept,
    Review,
    Reject,
}

fn compact(value: &str) -> String {
    value.chars().filter(|c| !c.is_whitespace()).collect()
}

fn valid_iban(value: &str) -> bool {
    if !registry_iban_shape(value) {
        return false;
    }
    let bytes = value.as_bytes();
    if !(2..=98).contains(&(10 * (bytes[2] - b'0') + bytes[3] - b'0')) {
        return false;
    }
    let mut remainder = 0;
    for byte in bytes[4..].iter().chain(&bytes[..4]).copied() {
        remainder = if byte.is_ascii_digit() {
            (remainder * 10 + u32::from(byte - b'0')) % 97
        } else {
            (remainder * 100 + u32::from(byte.to_ascii_uppercase() - b'A') + 10) % 97
        };
    }
    remainder == 1
}

const IBAN_FIELD: &str = r"(?i)iban(?:[\p{Zs}\t]+\p{L}+){0,4}[\p{Zs}\t]*[:=][\p{Zs}\t]*";

pub(super) fn iban_field_prefix(value: &str) -> Option<usize> {
    static PREFIX: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(&format!(r"^{IBAN_FIELD}")).unwrap());
    PREFIX.find(value).map(|field| field.end())
}

pub(super) fn validate_model(
    category: Category,
    value: &str,
    before: &str,
    after: &str,
) -> ModelValidation {
    use ModelValidation::*;
    static IBAN_CUE: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(&format!(r"\b{IBAN_FIELD}$")).unwrap());
    static ACCOUNT_CUE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)\b(?:compte(?:[\p{Zs}\t]+bancaire)?|rib)[\p{Zs}\t:=]+$").unwrap()
    });
    static FRENCH_PHONE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"^(?:0[1-9][0-9]{8}|(?:\+33|0033)(?:\(0\))?[1-9][0-9]{8})$").unwrap()
    });
    static INTERNATIONAL_PHONE: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"^(?:\+|00)[1-9][0-9]{7,14}$").unwrap());
    static PLATE: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?i)^[a-z]{2}-[0-9]{3}-[a-z]{2}$").unwrap());
    static PASSPORT: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?i)^[0-9]{2}[a-z]{2}[0-9]{5}$").unwrap());

    if !matches!(
        category,
        Category::Iban
            | Category::CreditCard
            | Category::BankAccount
            | Category::PhoneNumber
            | Category::Email
            | Category::LicensePlate
            | Category::Passport
    ) {
        return Accept;
    }
    let normalized = compact(value);
    let bytes = normalized.as_bytes();
    let digits = bytes.iter().filter(|byte| byte.is_ascii_digit()).count();
    let numeric = bytes.iter().all(|byte| byte.is_ascii_digit());
    let line = before.rsplit(['\n', '\r']).next().unwrap_or_default();
    let iban_prefix = bytes.get(..4).is_some_and(|head| {
        head[..2].iter().all(u8::is_ascii_alphabetic) && head[2..].iter().all(u8::is_ascii_digit)
    });
    let classify = |accepted, ambiguous| {
        if accepted {
            Accept
        } else if ambiguous {
            Review
        } else {
            Reject
        }
    };
    match category {
        Category::Iban => {
            // The deterministic French rule already catches the complete
            // shape. For model candidates, reject spans glued to a word
            // or hyphenated reference even if their checksum happens to pass.
            let edge = |c: char| super::surface::word(c) || super::surface::name_hyphen(c);
            if value.contains('\t')
                || value.bytes().filter(|&b| b == b'\n').count() > 1
                || before.chars().next_back().is_some_and(edge)
                || after.chars().next().is_some_and(edge)
            {
                return Reject;
            }
            classify(
                valid_iban(&normalized),
                bytes.len() <= 40
                    && bytes
                        .iter()
                        .all(|byte| byte.is_ascii_alphanumeric() || *byte == b'-')
                    && ((iban_prefix && digits >= 6) || (digits >= 3 && IBAN_CUE.is_match(line))),
            )
        }
        Category::CreditCard => {
            let separators = normalized
                .bytes()
                .all(|byte| byte.is_ascii_digit() || byte == b'-');
            classify(
                separators
                    && (13..=19).contains(&digits)
                    && luhn(normalized.bytes().filter(u8::is_ascii_digit)),
                separators && (8..=21).contains(&digits),
            )
        }
        Category::BankAccount => classify(
            numeric && (6..=34).contains(&digits) && ACCOUNT_CUE.is_match(line),
            numeric && (6..=34).contains(&digits),
        ),
        Category::PhoneNumber => {
            let characters = bytes
                .iter()
                .all(|byte| byte.is_ascii_digit() || b"+.-()".contains(byte));
            let shape = normalized.replace(['.', '-'], "");
            let french_prefix = shape.starts_with("+33") || shape.starts_with("0033");
            let valid_shape = FRENCH_PHONE.is_match(&shape)
                || (!french_prefix && INTERNATIONAL_PHONE.is_match(&shape));
            classify(
                characters && valid_shape && valid(category, value, before, after),
                characters && (7..=16).contains(&digits),
            )
        }
        Category::Email => {
            let has_at = value.contains('@');
            let valid_email = value.split_once('@').is_some_and(|(local, domain)| {
                !local.is_empty()
                    && local.split('.').all(|part| !part.is_empty())
                    && local.bytes().all(|byte| {
                        byte.is_ascii_alphanumeric() || b".!#$%&'*+/=?^_`{|}~-".contains(&byte)
                    })
                    && domain.rsplit_once('.').is_some_and(|(_, tld)| {
                        tld.len() >= 2 && tld.bytes().all(|byte| byte.is_ascii_alphabetic())
                    })
                    && domain.split('.').all(|label| {
                        !label.is_empty()
                            && !label.starts_with('-')
                            && !label.ends_with('-')
                            && label
                                .bytes()
                                .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
                    })
            });
            classify(
                valid_email,
                has_at && !value.chars().any(char::is_whitespace),
            )
        }
        Category::LicensePlate => classify(
            PLATE.is_match(&normalized),
            bytes.len() <= 12
                && digits >= 2
                && bytes.iter().any(u8::is_ascii_alphabetic)
                && bytes
                    .iter()
                    .all(|byte| byte.is_ascii_alphanumeric() || *byte == b'-'),
        ),
        Category::Passport => classify(
            PASSPORT.is_match(&normalized),
            bytes.len() <= 14 && digits >= 5 && bytes.iter().all(u8::is_ascii_alphanumeric),
        ),
        _ => Accept,
    }
}
