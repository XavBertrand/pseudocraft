//! Direct identifiers in typed fields. Without contextual evidence these
//! shapes are also ordinary business references; do not scan unlabelled text.
use super::{
    ByteSpan, Category, Confidence, Detection, DetectionSource, rules,
    surface::{boundary, name_hyphen, word},
};
use regex::Regex;
use std::sync::LazyLock;
use unicode_normalization_alignments::{UnicodeNormalization, char::is_combining_mark};

const NUMBER: &str = r"(?:num[eé]ro|number|n[°ºo]\.?|n\.)";
const SEP: &str = r"(?:[\p{Zs}]{0,8}[:=–—-][\p{Zs}]{0,8}(?:\r?\n[\p{Zs}]{0,24})?|[\p{Zs}]{0,8}\r?\n[\p{Zs}]{0,24}|[\p{Zs}]{1,8}|[\p{Zs}]{0,8}\t[\p{Zs}]{0,8})";
const LABEL_BREAK: &str = r"[\p{Zs}]{0,6}:?[\p{Zs}]{0,6}\r?\n[\p{Zs}]{0,20}";
const GAP: &str = r"(?:[\p{Zs}]{0,3}|[\p{Zs}]{0,2}[-\x{2010}\x{2011}][\p{Zs}]{0,2})";
const ID: &str = r"(?:[0-9]{3}(?:[\p{Zs}-]?[0-9]{3}){3}|[0-9]{2}[\p{Zs}]?[A-Z]{2}[\p{Zs}]?[0-9]{5,8}|[A-Z0-9](?:[A-Z0-9-]{5,16})[A-Z0-9])";
const PASSPORT: &str = r"[A-Z0-9](?:[A-Z0-9]|[\p{Zs}]{1,2}){5,17}[A-Z0-9]";
const CARD: &str = r"(?:[0-9][\p{Zs}\x{2010}\x{2011}-]?){12,18}[0-9]";
const DRIVING_CONNECTOR: &str = r"(?:est|était|comme)";
const LONG_DRIVING: &str = r"[A-Z0-9][A-Z0-9.\x{2010}\x{2011}-]{15,46}[A-Z0-9]";
const GROUPED_DRIVING: &str = r"[A-Z0-9][A-Z0-9.\p{Zs}\x{2010}\x{2011}-]{16,47}[A-Z0-9]";

fn driving_title() -> &'static str {
    r"(?:permis (?:de )?conduire|titre de conduite|licen[cs]e (?:de conduite|du conducteur)|driving licen[cs]e|driver(?:['’]s)? licen[cs]e)"
}

fn driving_label() -> String {
    let licence = driving_title();
    format!(
        r"(?:(?:{NUMBER}|r[eé]f[eé]rence) (?:du |de (?:la )?)?{licence}|{NUMBER} (?:du|de) permis|{licence}(?: {NUMBER}|{LABEL_BREAK}{NUMBER})?)"
    )
}

/// Closed, same-line grammar for an explicitly numbered driving field.
fn bridged_driving_label() -> String {
    let space = r"[\p{Zs}]{1,4}";
    let title = driving_title().replace(' ', space);
    let determiner = format!(r"(?:du|de(?:{space}(?:la|mon|ton|son|notre|votre|leur|ce))?)");
    let verb = format!(
        r"(?:est{space}(?:requis|nécessaire|demandé|obligatoire)|doit{space}être{space}(?:indiqué|fourni|renseigné))"
    );
    let purpose = format!(
        r"(?:{space}pour{space}(?:la|le|une|un){space}(?:vérification|contrôle|validation)(?:{space}(?:administrati(?:f|ve)|interne))?)?"
    );
    format!(
        r"{NUMBER}{space}{determiner}{space}{title}{space}{verb}{purpose}[\p{{Zs}}]{{0,4}}:[\p{{Zs}}]{{0,8}}"
    )
}

fn patterns() -> &'static [(Category, Regex)] {
    static RULES: LazyLock<Vec<(Category, Regex)>> = LazyLock::new(|| {
        let nir_body = format!(
            r"[1-8]{GAP}[0-9]{{2}}{GAP}[0-9]{{2}}{GAP}(?:2[AB]|[0-9]{{2}}){GAP}[0-9]{{3}}{GAP}[0-9]{{3}}(?:{GAP}[0-9]{{2}})?"
        );
        let person_title = r"(?:carte(?: nationale)? d['’]identit[ée]|CNI)";
        let social = r"(?:s[eé]curit[eé] sociale|s[eé]cu\.?|assur[eé] social)";
        let staff = format!(
            r"(?:{NUMBER}|identifiant|matricule|ID) (?:d['’]|(?:de|du) )?(?:employ[eé]e?|salari[eé]e?|personnel)"
        );
        let card = r"(?:carte (?:bancaire|de (?:paiement|cr[eé]dit|d[eé]bit))|CB|(?:credit|debit|payment) card|PAN)";
        [
            (
                Category::Nir,
                format!(r"(?:NIR(?: {NUMBER})?|{NUMBER} (?:d['’]inscription au r[eé]pertoire|(?:de )?{social})|{social}(?:[\p{{Zs}}]*[:–—,-])? (?:(?:sous|avec) (?:le )?)?{NUMBER})"),
                nir_body,
            ),
            (
                Category::DrivingLicence,
                driving_label(),
                format!(r"(?:{LONG_DRIVING}|{ID})"),
            ),
            (
                Category::EmployeeId,
                staff,
                r"[A-Z0-9][A-Z0-9._/-]{2,22}[A-Z0-9]".into(),
            ),
            (
                Category::IdentityCard,
                format!(r"(?:(?:{NUMBER}|r[eé]f[eé]rence) (?:de (?:la )?)?{person_title}|{person_title}(?: {NUMBER}(?: du titre)?)?)"),
                ID.into(),
            ),
            (
                Category::Passport,
                format!(r"(?:{NUMBER} (?:du |de (?:son )?|de son |son )?passeport|passeport(?:[\p{{Zs}}-]+{NUMBER})?|passport {NUMBER}|passeport\r?\n{NUMBER} du document)"),
                PASSPORT.into(),
            ),
            (
                Category::CreditCard,
                format!(r"(?:(?:{NUMBER} (?:de (?:sa |la )?)?)?{card}(?: {NUMBER}|{LABEL_BREAK}{NUMBER})?|card {NUMBER}|{NUMBER} (?:de |de la )carte)"),
                CARD.into(),
            ),
        ]
        .into_iter()
        .map(|(category, label, value)| {
            // Inline prose is allowed only after a typed number cue and a
            // closed connector. Never scan an arbitrary window for digits.
            let label = label.replace(' ', r"[\p{Zs}]+");
            let connector = if category == Category::DrivingLicence {
                DRIVING_CONNECTOR
            } else {
                "est"
            };
            let prefix = format!(
                r"(?<label>{label})(?:{SEP}(?:{connector}[\p{{Zs}}]+)?|[\p{{Zs}}]+indiqu[eé](?:[\p{{Zs}}]+(?:au|sur le)[\p{{Zs}}]+[\p{{L}}]{{1,24}})?[\p{{Zs}}]+est[\p{{Zs}}]+)"
            );
            let prefix = if category == Category::DrivingLicence {
                format!(r"(?:{prefix}|{})", bridged_driving_label())
            } else {
                prefix
            };
            let re = Regex::new(&format!(r"(?i)\b{prefix}(?<v>{value})"))
                .expect("static direct identifier rules");
            (category, re)
        })
        .collect()
    });
    &RULES
}

pub(super) fn detect(text: &str) -> Vec<Detection> {
    let mut result = Vec::new();
    for (category, pattern) in patterns() {
        for captures in pattern.captures_iter(text) {
            let item = captures.name("v").expect("value capture");
            // Passports may have grouping whitespace, but cannot end in prose.
            // Trim only a trailing alphabetic word after a complete numeric tail;
            // otherwise retain the bounded full capture or abstain below.
            let raw = item.as_str();
            let raw = if *category == Category::Passport {
                raw.split_inclusive(char::is_whitespace)
                    .scan(0, |len, part| {
                        *len += part.trim_end().len();
                        let end = *len;
                        *len += part.len() - part.trim_end().len();
                        Some(end)
                    })
                    .find(|&end| passport_shape(&raw[..end]))
                    .map_or(raw, |end| &raw[..end])
            } else {
                raw
            };
            let end = item.start() + raw.len();
            if !whole_field_value(text, item.start(), end) {
                continue;
            }
            let compact: String = raw
                .chars()
                .filter(|c| !c.is_whitespace() && !matches!(c, '-' | '\u{2010}' | '\u{2011}' | '.'))
                .collect();
            let digits = compact.bytes().filter(u8::is_ascii_digit).count();
            let accepted = match category {
                Category::Nir => {
                    rules::valid_nir(&compact.to_ascii_uppercase())
                        || (matches!(
                            digits + compact.bytes().filter(u8::is_ascii_alphabetic).count(),
                            13 | 15
                        ) && rules::usual_nir_shape(&compact))
                }
                Category::CreditCard => {
                    let label = captures
                        .name("label")
                        .expect("label capture")
                        .as_str()
                        .to_lowercase();
                    let weak = label.starts_with("card")
                        || (label.ends_with("carte") && !label.starts_with("carte "));
                    let checksum = rules::luhn(compact.bytes());
                    card_shape(raw, digits, checksum) && (!weak || checksum)
                }
                Category::Passport => passport_shape(raw),
                Category::DrivingLicence => driving_shape(raw),
                Category::IdentityCard => (7..=16).contains(&compact.len()) && digits >= 4,
                Category::EmployeeId => {
                    digits >= 2 && compact.bytes().any(|b| b.is_ascii_alphabetic())
                }
                _ => false,
            };
            if accepted {
                result.push(Detection {
                    span: ByteSpan {
                        start: item.start(),
                        end,
                    },
                    category: *category,
                    confidence: Confidence(1.0),
                    source: DetectionSource::Rule,
                    identity: None,
                });
            }
        }
    }
    result.extend(short_social_security_fields(text));
    result.extend(grouped_driving_fields(text));
    result.extend(accented_driving_fields(text));
    result
}

pub(super) fn whole_field_value(text: &str, start: usize, end: usize) -> bool {
    let following = &text[end..];
    let after_spaces = following
        .trim_start_matches(|c: char| c.is_whitespace() && !matches!(c, '\t' | '\r' | '\n'));
    let decimal_continuation = following.starts_with([',', '.'])
        && following[1..].starts_with(|c: char| c.is_ascii_digit());
    let forbidden_continuation = after_spaces.starts_with(|c: char| c.is_ascii_digit())
        || following.starts_with(['/', '_'])
        || after_spaces.starts_with(['€', '$', '%', '£'])
        || decimal_continuation;
    boundary(text, start, end, true) && !forbidden_continuation
}

const NIR_CONTEXT_BYTES: usize = 1024;
const SHORT_SS: &str = r"S\.?[\p{Zs}]{0,2}S\.?";

fn nir_value_pattern() -> String {
    format!(
        r"[1-8]{GAP}[0-9]{{2}}{GAP}[0-9]{{2}}{GAP}(?:2[AB]|[0-9]{{2}}){GAP}[0-9]{{3}}{GAP}[0-9]{{3}}(?:{GAP}|[\p{{Zs}}]{{0,3}}/[\p{{Zs}}]{{0,3}})[0-9]{{2}}"
    )
}

fn payroll_context() -> &'static Regex {
    static PAYROLL: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
            r"(?i)\b(?:bulletin(?:[\p{Zs}]+de)?[\p{Zs}]+(?:paie|salaire)|fiche[\p{Zs}]+de[\p{Zs}]+paie|cotisations[\p{Zs}]+sociales|salaire[\p{Zs}]+brut|net[\p{Zs}]+[aà][\p{Zs}]+payer|urssaf)\b",
        )
        .expect("static payroll context")
    });
    &PAYROLL
}

pub(super) fn business_prefix() -> &'static Regex {
    static BUSINESS_PREFIX: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)\b(?:r[eé]f(?:[eé]rence)?\.?|(?:n[°º]|num[eé]ro)[\p{Zs}]+(?:de[\p{Zs}]+)?(?:dossier|facture|lot)|matricule|montant|compte|dossier|facture|lot)[:\p{Zs}]{1,8}$")
            .expect("static business field prefix")
    });
    &BUSINESS_PREFIX
}

/// "SS" is less specific than NIR or « sécurité sociale ». Require a complete
/// number and a delimited label. A usual shape with a bad checksum is only
/// sufficient near other evidence of a payroll document. Even a valid
/// checksum is insufficient for the bare abbreviation without that context.
fn short_social_security_fields(text: &str) -> impl Iterator<Item = Detection> + '_ {
    static FIELD: LazyLock<Regex> = LazyLock::new(|| {
        let number = format!(r"{NUMBER}[\p{{Zs}}]{{0,4}}{SHORT_SS}");
        let delim = r"[\p{Zs}]{0,8}[:=：][\p{Zs}]{0,8}(?:\r?\n[\p{Zs}]{0,24})?";
        let value = nir_value_pattern();
        Regex::new(&format!(
            r"(?i)\b(?:(?:(?<numbered>{number})|{SHORT_SS}){delim}|(?<undelimited>{number})[\p{{Zs}}]{{1,8}})(?<v>{value})"
        ))
        .expect("static short social security field")
    });
    FIELD.captures_iter(text).filter_map(|capture| {
        let v = capture.name("v")?;
        let label_start = capture.get(0)?.start();
        if !boundary(text, label_start, v.end(), true)
            || !whole_field_value(text, v.start(), v.end())
        {
            return None;
        }
        let context_start = text.ceil_char_boundary(label_start.saturating_sub(NIR_CONTEXT_BYTES));
        let context_end =
            text.floor_char_boundary(v.end().saturating_add(NIR_CONTEXT_BYTES).min(text.len()));
        let before = text[context_start..label_start]
            .rsplit('\u{000c}')
            .next()
            .unwrap_or_default();
        let after = text[v.end()..context_end]
            .split('\u{000c}')
            .next()
            .unwrap_or_default();
        if business_prefix().is_match(before) {
            return None;
        }
        let compact = v
            .as_str()
            .chars()
            .filter(char::is_ascii_alphanumeric)
            .collect::<String>()
            .to_ascii_uppercase();
        let payroll = payroll_context().is_match(before) || payroll_context().is_match(after);
        let numbered = capture.name("numbered").is_some() || capture.name("undelimited").is_some();
        let validated = rules::valid_nir(&compact);
        let confirmed = if payroll {
            validated || rules::usual_nir_shape(&compact)
        } else {
            numbered && validated
        };
        confirmed.then_some(Detection {
            span: ByteSpan {
                start: v.start(),
                end: v.end(),
            },
            category: Category::Nir,
            confidence: Confidence(1.0),
            source: DetectionSource::Rule,
            identity: None,
        })
    })
}

/// A malformed banking field may not appear in the ordinary detector's
/// candidates. Its explicit label still rules out a competing SS association.
pub(super) fn competing_financial_line(prefix: &str) -> bool {
    static LABEL: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)\b(?:IBAN|RIB|BIC|carte[\p{Zs}]+bancaire|compte[\p{Zs}]+bancaire|montant(?:[\p{Zs}]+TTC)?)\b[\p{Zs}]{0,8}[:=：]")
            .expect("static competing financial label")
    });
    let current_line = prefix.rsplit('\n').next().unwrap_or_default();
    LABEL.is_match(current_line)
}

/// Measure the exact byte extent of a short social-security label in an OCR
/// element starting with that label. Whitespace before or after it is not part
/// of the returned span.
pub fn ocr_nir_label_prefix(text: &str) -> Option<usize> {
    static LABEL: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(&format!(
            r"(?i)\A(?:{NUMBER}[\p{{Zs}}]{{0,4}})?{SHORT_SS}[\p{{Zs}}]{{0,8}}[:=：]"
        ))
        .expect("static OCR social security label")
    });
    LABEL.find(text).map(|m| m.end())
}

/// Measure a canonical-shaped NIR prefix. This does not certify the end of the
/// field or its meaning; it is only a tokenizer for scoped document evidence.
pub fn ocr_nir_value_prefix(text: &str) -> Option<usize> {
    static VALUE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(&format!(r"(?i)\A{}", nir_value_pattern())).expect("static OCR NIR shape")
    });
    VALUE.find(text).map(|m| m.end())
}

/// Separate evidence families for OCR whose label was not retained.
fn corroborated_payroll_context(near: &str, page: &str) -> bool {
    static MARKERS: LazyLock<[Regex; 3]> = LazyLock::new(|| {
        [
            r"(?i)\b(?:bulletin(?:[\p{Zs}]+de)?[\p{Zs}]+(?:paie|salaire)|fiche[\p{Zs}]+de[\p{Zs}]+paie)\b",
            r"(?i)\b(?:cotisations?|urssaf|contributions?[\p{Zs}]+sociales?|sécurité[\p{Zs}]+sociale)\b",
            r"(?i)\b(?:salaire[\p{Zs}]+brut|net[\p{Zs}]+(?:[aà][\p{Zs}]+payer|imposable|social))\b",
        ]
        .map(|pattern| Regex::new(pattern).expect("static corroborated payroll marker"))
    });
    MARKERS[0].is_match(near) && MARKERS[1..].iter().all(|pattern| pattern.is_match(page))
}

/// OCR metadata never supplies replacement text. Recheck all lexical evidence
/// against the input that will actually be rewritten.
pub(super) fn ocr_nir_candidate(
    text: &str,
    field: super::OcrNirField,
) -> Option<(Detection, bool)> {
    let source_page = field.page.slice(text).ok()?;
    if source_page.contains('\u{000c}') {
        return None;
    }
    let value = field.value.slice(text).ok()?;
    let (first, last) = match field.label {
        Some(label) => {
            let surface = label.slice(text).ok()?;
            if (label.start < field.value.end && field.value.start < label.end)
                || ocr_nir_label_prefix(surface) != Some(surface.len())
                || text[..label.start]
                    .chars()
                    .next_back()
                    .is_some_and(|c| word(c) || name_hyphen(c) || matches!(c, '\'' | '’'))
            {
                return None;
            }
            (
                label.start.min(field.value.start),
                label.end.max(field.value.end),
            )
        }
        None if !field.end_proven => (field.value.start, field.value.end),
        None => return None,
    };
    if first < field.page.start
        || last > field.page.end
        || last - first > NIR_CONTEXT_BYTES
        || ocr_nir_value_prefix(value) != Some(value.len())
        || !boundary(text, field.value.start, field.value.end, true)
    {
        return None;
    }
    let near_start = text.ceil_char_boundary(
        first
            .saturating_sub(NIR_CONTEXT_BYTES)
            .max(field.page.start),
    );
    let near_end =
        text.floor_char_boundary(last.saturating_add(NIR_CONTEXT_BYTES).min(field.page.end));
    if field
        .label
        .is_some_and(|label| business_prefix().is_match(&text[near_start..label.start]))
        || business_prefix().is_match(&text[near_start..field.value.start])
        || competing_financial_line(&text[near_start..field.value.start])
        || !payroll_context().is_match(&text[near_start..near_end])
    {
        return None;
    }

    let compact = value
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .collect::<String>()
        .to_ascii_uppercase();
    let verified_key = rules::valid_nir(&compact);
    if !(verified_key || rules::usual_nir_shape(&compact)) {
        return None;
    }
    let complete = whole_field_value(text, field.value.start, field.value.end);
    if field.label.is_none()
        && (!verified_key
            || complete
            || !corroborated_payroll_context(&text[near_start..near_end], source_page))
    {
        return None;
    }
    if !complete {
        // Only a separated numerical neighbor warrants explicit review.
        // Never reinterpret a currency, decimal, slash, or continued token.
        let remainder = &text[field.value.end..field.page.end];
        let tail = remainder
            .trim_start_matches(|c: char| c.is_whitespace() && !matches!(c, '\t' | '\r' | '\n'));
        if tail.len() == remainder.len() || !tail.starts_with(|c: char| c.is_ascii_digit()) {
            return None;
        }
    }

    Some((
        Detection {
            span: field.value,
            category: Category::Nir,
            confidence: Confidence(1.0),
            source: DetectionSource::Rule,
            identity: None,
        },
        field.label.is_some() && field.end_proven && complete && verified_key,
    ))
}

/// An accented uppercase Latin name segment can belong to a documented
/// identifier field. Require either an explicit number label or a delimited
/// field; never use the shape alone to decide a generic business reference.
fn accented_driving_fields(text: &str) -> impl Iterator<Item = Detection> + '_ {
    static LABELLED: LazyLock<Regex> = LazyLock::new(|| {
        let title = driving_title().replace(' ', r"[\p{Zs}]+");
        let numbered = format!(
            r"(?:{NUMBER}[\p{{Zs}}]+(?:(?:du|de(?:[\p{{Zs}}]+la)?)[\p{{Zs}}]+)?{title}|{title}[\p{{Zs}}]+{NUMBER})"
        );
        let explicit = r"[\p{Zs}]{0,8}[:=][\p{Zs}]{0,8}";
        let unit = r"(?:[0-9]|[\p{Latin}&&\p{Lu}]\p{M}{0,2})";
        let bridged = bridged_driving_label();
        Regex::new(&format!(
            r"(?i)\b(?:{numbered}{SEP}(?:{DRIVING_CONNECTOR}[\p{{Zs}}]+)?|{title}{explicit}|{bridged})(?-i:(?<v>{unit}(?:[.\x{{2010}}\x{{2011}}-]?{unit}){{16,35}}))"
        ))
        .expect("static accented direct identifier rule")
    });
    LABELLED.captures_iter(text).filter_map(|capture| {
        let v = capture.name("v")?;
        let raw = v.as_str();
        // Keep exact UTF-8 bytes for capture and replacement. Normalization
        // is only for shape checks, and must never change the exported span.
        let next = text[v.end()..]
            .trim_start_matches(|c: char| c.is_whitespace() && !matches!(c, '\r' | '\n' | '\t'));
        if raw.is_ascii()
            || !whole_field_value(text, v.start(), v.end())
            || next.starts_with(char::is_uppercase)
        {
            return None;
        }
        let folded: String = raw
            .nfd()
            .map(|(c, _)| c)
            .filter(|&c| !is_combining_mark(c))
            .collect();
        let alphabet_ok = folded
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '\u{2010}' | '\u{2011}'));
        (alphabet_ok && driving_shape(&folded)).then_some(Detection {
            span: ByteSpan {
                start: v.start(),
                end: v.end(),
            },
            category: Category::DrivingLicence,
            confidence: Confidence(1.0),
            source: DetectionSource::Rule,
            identity: None,
        })
    })
}

/// Spaced long references are valid only as an entire explicitly labelled
/// field; never join tokens across an arbitrary stretch of running text.
fn grouped_driving_fields(text: &str) -> impl Iterator<Item = Detection> + '_ {
    static LABELLED: LazyLock<Regex> = LazyLock::new(|| {
        let label = driving_label().replace(' ', r"[\p{Zs}]+");
        let bridged = bridged_driving_label();
        Regex::new(&format!(
            r"(?im)\b(?:{label}{SEP}(?:{DRIVING_CONNECTOR}[\p{{Zs}}]+)?|(?<bridge>{bridged}))(?-i:(?<v>{GROUPED_DRIVING}))(?:[\p{{Zs}}]{{0,8}}[;,|)\r\n]|[.](?:[\p{{Zs}}]|$)|[\p{{Zs}}]+(?-i:[a-z])|[\p{{Zs}}]{{0,8}}$)"
        )).unwrap()
    });
    LABELLED.captures_iter(text).filter_map(|capture| {
        let v = capture.name("v")?;
        let raw = v.as_str();
        (raw.contains(char::is_whitespace)
            && driving_shape(raw)
            && (capture.name("bridge").is_none() || whole_field_value(text, v.start(), v.end())))
        .then_some(Detection {
            span: ByteSpan {
                start: v.start(),
                end: v.end(),
            },
            category: Category::DrivingLicence,
            confidence: Confidence(1.0),
            source: DetectionSource::Rule,
            identity: None,
        })
    })
}

fn driving_shape(raw: &str) -> bool {
    let len = raw.bytes().filter(u8::is_ascii_alphanumeric).count();
    let digits = raw.bytes().filter(u8::is_ascii_digit).count();
    let alph = len - digits;
    if (7..=16).contains(&len) {
        return digits >= 4;
    }
    (17..=36).contains(&len)
        && digits >= 7
        && alph >= 2
        && raw
            .split(|c: char| c.is_whitespace() || matches!(c, '.' | '-' | '\u{2010}' | '\u{2011}'))
            .filter(|s| !s.is_empty())
            .count()
            <= 9
}

fn card_shape(raw: &str, digits: usize, checksum: bool) -> bool {
    if !(13..=19).contains(&digits) {
        return false;
    }
    let parts: Vec<_> = raw
        .split(|c: char| c.is_whitespace() || matches!(c, '-' | '\u{2010}' | '\u{2011}'))
        .map(str::len)
        .collect();
    // Complete compact PANs, conventional groups of four, and the 4-6-5
    // profile are evidence. A whole compact id followed by "-123" is not
    // silently treated as a longer PAN.
    matches!(parts.as_slice(), [_] | [4, 6, 5] | [4, 4, 4, 1..=4])
        || (checksum && matches!(parts.as_slice(), [4, 4, 4, 4, 1..=3]))
}

fn passport_shape(raw: &str) -> bool {
    let compact: Vec<_> = raw.bytes().filter(u8::is_ascii_alphanumeric).collect();
    (8..=12).contains(&compact.len())
        && compact.iter().filter(|b| b.is_ascii_digit()).count() >= 5
        && compact.last().is_some_and(u8::is_ascii_digit)
        && (raw.split_whitespace().count() == 1
            || raw.split_whitespace().all(|part| part.len() <= 5))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn typed_fields_cover_exact_utf8_spans() {
        for (text, value, category) in [
            (
                "N° d'inscription au répertoire : 2\u{a0}83\u{a0}02\u{a0}75\u{a0}999\u{a0}000",
                "2\u{a0}83\u{a0}02\u{a0}75\u{a0}999\u{a0}000",
                Category::Nir,
            ),
            (
                "titre de conduite : 000 000 002 147",
                "000 000 002 147",
                Category::DrivingLicence,
            ),
            (
                "numéro de la Carte Nationale d’Identité : AA12BC345",
                "AA12BC345",
                Category::IdentityCard,
            ),
            (
                "N° du passeport\r\n  00 XX 00084",
                "00 XX 00084",
                Category::Passport,
            ),
            (
                "carte de débit : 5105-1051-0510-5100",
                "5105-1051-0510-5100",
                Category::CreditCard,
            ),
        ] {
            let hits = detect(text);
            assert_eq!(hits.len(), 1, "{category:?}");
            assert_eq!(hits[0].category, category);
            assert_eq!(hits[0].span.slice(text).unwrap(), value);
        }
    }

    #[test]
    fn inverse_labels_and_long_fields_stay_on_the_exact_value() {
        let body = "2760676998000";
        let n = body.parse::<u64>().unwrap();
        let nir = format!("{body}{:02}", 97 - n % 97);
        let cases = [
            (
                format!("Sécurité sociale, sous le numéro : {nir}; facture QF-8841"),
                nir.as_str(),
                Category::Nir,
            ),
            (
                "Permis de conduire : X9.RZP.72.JM.2008.2.001284.RIVAGE; TVA 22,40 €".into(),
                "X9.RZP.72.JM.2008.2.001284.RIVAGE",
                Category::DrivingLicence,
            ),
            (
                "Titre de conduite : XT8 R4 2128 008234 MISTRAL; dossier F-774".into(),
                "XT8 R4 2128 008234 MISTRAL",
                Category::DrivingLicence,
            ),
            (
                "La référence de licence du conducteur est UF9 Q5 2188 006824 TAMARIS puis classée.".into(),
                "UF9 Q5 2188 006824 TAMARIS",
                Category::DrivingLicence,
            ),
            (
                "La déclaration donne le numéro du titre de conduite comme MN3 ZA 2210 014287 RONCIER pour contrôle.".into(),
                "MN3 ZA 2210 014287 RONCIER",
                Category::DrivingLicence,
            ),
            (
                "Carte de paiement :\n  Numéro = 4111-1111-1111-1112".into(),
                "4111-1111-1111-1112",
                Category::CreditCard,
            ),
            (
                "ID d’employée : EXZ180047; facture 45-118".into(),
                "EXZ180047",
                Category::EmployeeId,
            ),
            (
                "Le numéro du permis de conduire est XT8 R4 2128 008234 MISTRAL puis classé."
                    .into(),
                "XT8 R4 2128 008234 MISTRAL",
                Category::DrivingLicence,
            ),
            (
                "Payment card number = 4000-0000-0000-0000-006".into(),
                "4000-0000-0000-0000-006",
                Category::CreditCard,
            ),
        ];
        for (text, value, category) in cases {
            let hits = detect(&text);
            assert_eq!(hits.len(), 1, "{category:?}");
            assert_eq!(hits[0].category, category);
            assert_eq!(hits[0].span.slice(&text).unwrap(), value);
        }
    }

    #[test]
    fn accented_driving_field_preserves_the_original_unicode_span() {
        for value in ["W8.DR.2022.000314.SÉPIA", "W8.DR.2022.000314.SE\u{301}PIA"] {
            for label in ["Permis de conduire :", "Numéro du titre de conduite"] {
                let text = format!("{label} {value}; montant : 1 270,09 €");
                let hits = detect(&text);
                assert_eq!(hits.len(), 1);
                assert_eq!(hits[0].category, Category::DrivingLicence);
                assert_eq!(hits[0].span.slice(&text).unwrap(), value);
            }
        }
        for text in [
            "Référence de facture : W8.DR.2022.000314.SÉPIA",
            "Permis de construire : W8.DR.2022.000314.SÉPIA",
            "Permis de conduire et dossier W8.DR.2022.000314.SÉPIA",
            "Numéro du titre de conduite W8.DR.2022.000314.SÉPIA/123",
            "Numéro du titre de conduite W8.DR.2022.000314.SÉPIA Q7",
        ] {
            assert!(detect(text).is_empty(), "{text}");
        }
    }

    #[test]
    fn short_driving_field_bridge_keeps_existing_formats_and_utf8_offsets() {
        for (label, value, end) in [
            (
                "Préambule : le numéro de votre permis de conduire est requis pour la vérification\u{202f}:",
                "R4 ALP 66 FR 2090 8 103442 NUAGE",
                ".\nDossier suivant",
            ),
            (
                "Numéro du titre de conduite est demandé pour le contrôle interne :",
                "LX37-912A",
                "; facture suivante.",
            ),
            (
                "N° de son permis de conduire doit être fourni :",
                "W8.DR.2022.000314.SE\u{301}PIA",
                "; montant : 1 270,09 €",
            ),
        ] {
            let text = format!("{label} {value}{end}");
            let hits = detect(&text);
            assert_eq!(hits.len(), 1, "{label}");
            assert_eq!(hits[0].category, Category::DrivingLicence);
            let start = label.len() + 1;
            assert_eq!(
                hits[0].span,
                ByteSpan {
                    start,
                    end: start + value.len()
                }
            );
            assert_eq!(hits[0].span.slice(&text).unwrap(), value);
        }
    }

    #[test]
    fn driving_field_bridge_does_not_consume_untyped_or_ambiguous_values() {
        let v = "R4 ALP 66 FR 2090 8 103442 NUAGE";
        for text in [
            format!("Numéro de facture est requis pour la vérification : {v}."),
            format!(
                "Numéro de votre permis de conduire est requis pour la vérification de la commande : {v}."
            ),
            format!("Numéro du permis de conduire est requis ; numéro de facture : {v}."),
            format!(
                "Numéro de votre permis de conduire est demandé pour un contrôle interne : {v} €."
            ),
            format!("Numéro du permis de conduire ou la référence du dossier est requis : {v}."),
            format!("Veuillez fournir la copie de son {v}."),
            format!("Numéro d’identification : {v}."),
            format!("Numéro du permis de conduire est requis pour la vérification = {v}."),
            format!("Numéro du permis de conduire est requis\npour la vérification : {v}."),
            "Numéro du titre de conduite est demandé : 123,45 €".to_owned(),
            "Numéro du permis de conduire est requis : AB12/54321".to_owned(),
        ] {
            assert!(detect(&text).is_empty(), "{text}");
        }
    }

    #[test]
    fn unrelated_codes_and_boundaries_remain_literal() {
        for text in [
            "Carte d'identité du produit : PRD-992155",
            "Permis de démolir : 001712034584",
            "Passeport ou bon de commande : 00XX00922",
            "Numéro de carte de fidélité : 5105105105105100",
            "Paiement carte bancaire : 5105105105105100 €",
            "Carte bancaire : 5105105105105100-234",
            "Passeport : 00XX00922AB",
            "numéro du permis :\n\n000000010042",
            "N° assuré social :\t2\t83 02 75 999 000",
            "Carte bancaire : 5105\t1051\t0510\t5100",
            "Crédit : 5105105105105100",
            "Carte bancaire : reçu FAC-2026-099167, total 1 270,09 €",
            "N° de carte d’identité ou référence de dossier : DOSS-2027-30185",
            "Échéance du permis de conduire : 18/12/2030",
            "NIR : 1 250,00 € (montant de la régularisation)",
            "Passeport, date de dépôt : 20.09.2028",
            "Clause 16 du contrat ; article L. 1234-9 du Code du travail",
            "Référence de facture : FRX78120925 ; virement prévu le 24/09/2027",
            "carte d’identité\t\tAAA88219B",
            "Certificat de conformité : XT8 R4 2128 008234 MISTRAL",
            "Référence de facture : R7.AAB.41.K2.2028.9.381102.AURORE",
            "N° carte de fidélité : 4000 0000 0000 0000",
            "Numéro de carte : 4000 0000 0000 0000",
            "Carte de paiement :\nRéférence de facture : 4111-1111-1111-1112",
            "Carte de paiement :\n\nNuméro : 4111-1111-1111-1112",
            "Numéro d’identification : UF9.Q5.2188.006824.TAMARIS",
            "Sécurité sociale : taux de reversement 15,33 %",
            "Identifiant de l’article : EXZ180047",
        ] {
            assert!(detect(text).is_empty(), "{text}");
        }
    }
}
