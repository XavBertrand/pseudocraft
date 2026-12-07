//! Direct identifiers in typed fields. Without contextual evidence these
//! shapes are also ordinary business references; do not scan unlabelled text.
use super::{ByteSpan, Category, Confidence, Detection, DetectionSource, rules, surface::boundary};
use regex::Regex;
use std::sync::LazyLock;

const NUMBER: &str = r"(?:num[eé]ro|n[°ºo]\.?|n\.)";
const SEP: &str = r"(?:[\p{Zs}]{0,8}[:=–—-][\p{Zs}]{0,8}(?:\r?\n[\p{Zs}]{0,24})?|[\p{Zs}]{0,8}\r?\n[\p{Zs}]{0,24}|[\p{Zs}]{1,8}|[\p{Zs}]{0,8}\t[\p{Zs}]{0,8})";
const GAP: &str = r"(?:[\p{Zs}]{0,3}|[\p{Zs}]{0,2}[-\x{2010}\x{2011}][\p{Zs}]{0,2})";
const ID: &str = r"(?:[0-9]{3}(?:[\p{Zs}-]?[0-9]{3}){3}|[0-9]{2}[\p{Zs}]?[A-Z]{2}[\p{Zs}]?[0-9]{5,8}|[A-Z0-9](?:[A-Z0-9-]{5,16})[A-Z0-9])";
const PASSPORT: &str = r"[A-Z0-9](?:[A-Z0-9]|[\p{Zs}]{1,2}){5,17}[A-Z0-9]";
const CARD: &str = r"(?:[3-6][0-9]{3}(?:[\p{Zs}-]?[0-9]{4}){3}|3[0-9]{3}[\p{Zs}-]?[0-9]{6}[\p{Zs}-]?[0-9]{5}|[3-6][0-9]{12,18})";

fn patterns() -> &'static [(Category, Regex)] {
    static RULES: LazyLock<Vec<(Category, Regex)>> = LazyLock::new(|| {
        let nir_body = format!(
            r"[1-8]{GAP}[0-9]{{2}}{GAP}[0-9]{{2}}{GAP}(?:2[AB]|[0-9]{{2}}){GAP}[0-9]{{3}}{GAP}[0-9]{{3}}(?:{GAP}[0-9]{{2}})?"
        );
        let person_title = r"(?:carte(?: nationale)? d['’]identit[ée]|CNI)";
        let licence = r"(?:permis (?:de )?conduire|titre de conduite|driving licen[cs]e)";
        let card = r"(?:carte (?:bancaire|de (?:paiement|cr[eé]dit|d[eé]bit))|CB|(?:credit|debit|payment) card)";
        [
            (
                Category::Nir,
                format!(r"(?:NIR|(?:{NUMBER} (?:d['’]inscription au r[eé]pertoire|(?:de )?(?:s[eé]curit[eé] sociale|s[eé]cu\.?|assur[eé] social))))"),
                nir_body,
            ),
            (
                Category::DrivingLicence,
                format!(r"(?:(?:{NUMBER}|r[eé]f[eé]rence) (?:du |de (?:la )?)?{licence}|{NUMBER} du permis|{licence}(?: {NUMBER})?)"),
                ID.into(),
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
                format!(r"(?:(?:{NUMBER} (?:de (?:sa |la )?)?)?{card}(?: {NUMBER})?|card {NUMBER})"),
                CARD.into(),
            ),
        ]
        .into_iter()
        .map(|(category, label, value)| {
            // Inline prose is allowed only after a typed number cue and a
            // closed connector. Never scan an arbitrary window for digits.
            let label = label.replace(' ', r"[\p{Zs}]+");
            let re = Regex::new(&format!(
                r"(?i)\b(?<label>{label})(?:{SEP}(?:est[\p{{Zs}}]+)?|[\p{{Zs}}]+indiqu[eé](?:[\p{{Zs}}]+(?:au|sur le)[\p{{Zs}}]+[\p{{L}}]{{1,24}})?[\p{{Zs}}]+est[\p{{Zs}}]+)(?<v>{value})"
            )).expect("static direct identifier rules");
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
            let following = &text[end..];
            let after_spaces = following.trim_start_matches(|c: char| {
                c.is_whitespace() && !matches!(c, '\t' | '\r' | '\n')
            });
            if !boundary(text, item.start(), end, true)
                || after_spaces.starts_with(|c: char| c.is_ascii_digit())
                || following.starts_with(['/', '_'])
                || after_spaces.starts_with(['€', '$', '%', '£'])
                || (following.starts_with([',', '.'])
                    && following[1..].starts_with(|c: char| c.is_ascii_digit()))
            {
                continue;
            }
            let compact: String = raw
                .chars()
                .filter(|c| !c.is_whitespace() && !matches!(c, '-' | '\u{2010}' | '\u{2011}'))
                .collect();
            let digits = compact.bytes().filter(u8::is_ascii_digit).count();
            let label = captures.name("label").expect("label capture").as_str();
            let accepted = match category {
                Category::Nir => {
                    rules::valid_nir(&compact.to_ascii_uppercase())
                        || (matches!(
                            digits + compact.bytes().filter(u8::is_ascii_alphabetic).count(),
                            13 | 15
                        ) && rules::usual_nir_shape(&compact))
                }
                Category::CreditCard => {
                    let explicit = !label
                        .split_whitespace()
                        .next()
                        .is_some_and(|word| word.eq_ignore_ascii_case("card"));
                    (13..=19).contains(&digits) && (explicit || rules::luhn(compact.bytes()))
                }
                Category::Passport => passport_shape(raw),
                Category::IdentityCard | Category::DrivingLicence => {
                    (7..=16).contains(&compact.len()) && digits >= 4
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
    result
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
        ] {
            assert!(detect(text).is_empty(), "{text}");
        }
    }
}
