use super::{
    ByteSpan, rules,
    surface::{boundary, canonical},
};
use regex::Regex;
use std::sync::LazyLock;

/// Original UTF-8 ranges reserved for TXT structure and monetary values.
pub(super) struct ProtectedRanges(Vec<ByteSpan>);

pub(super) fn monetary_spans(text: &str) -> impl Iterator<Item = ByteSpan> + '_ {
    static MONEY: LazyLock<Regex> = LazyLock::new(|| {
        let number = r"(?:[0-9]{1,3}(?:[\p{Zs}\t][0-9]{3})+|[0-9]+)(?:[,.][0-9]+)?";
        let currency = r"(?:€|euros?|EUR|CHF|USD|GBP|\$|£)";
        Regex::new(&format!(
            r"(?i)(?:{number}[\p{{Zs}}\t]*(?:k[\p{{Zs}}\t]*)?{currency}|(?:€|EUR|CHF|USD|GBP|\$|£)[\p{{Zs}}\t]*{number})"
        ))
        .unwrap()
    });
    MONEY
        .find_iter(text)
        .filter(|v| boundary(text, v.start(), v.end(), false))
        .map(|v| ByteSpan {
            start: v.start(),
            end: v.end(),
        })
}

impl ProtectedRanges {
    pub(super) fn find(text: &str) -> Self {
        Self::find_with_iban_splits(text, &[])
    }

    pub(super) fn find_with_iban_splits(text: &str, iban_splits: &[ByteSpan]) -> Self {
        static ORDINAL: LazyLock<Regex> = LazyLock::new(|| {
            Regex::new(r"(?m)^[\p{Zs}\t]*(?<v>(?:#{1,6}[\p{Zs}\t]+)?[0-9]+(?:\.[0-9]+)*[.)])(?:[\p{Zs}\t]|\r?$)")
                .unwrap()
        });
        static LABEL: LazyLock<Regex> = LazyLock::new(|| {
            Regex::new(concat!(
                r"(?im)^[\p{Zs}\t]*(?:(?:#{1,6}|[-*+])[\p{Zs}\t]+)?",
                r"(?<v>(?:SPEAKER_\d+|cabinet|dossier|objet|date|de|à|cc|cci|contact|",
                r"dest\.|destinataire|en copie|copie|nom|courriel|e-mail|adresse(?: du cabinet| électronique| postale| du domicile)?|",
                r"identifiant(?: interne)? rh|matricule(?: rh)?|permis de conduire|tél\.?|téléphone(?: professionnel)?|portable|iban|siret|siren|nir|",
                r"titulaire du dossier|ancien nom|employeur précédent|honoraires|",
                r"(?:nom de l[’'])?élève|prénom|nom et prénom(?:s)?|professeur(?:e)? principal(?:e)?|",
                r"établissement(?: scolaire)?|date de naissance|ine|",
                r"(?:identifiant|matricule)(?:[\p{Zs}]+national)?(?:[\p{Zs}]+de[\p{Zs}]+l[’']|[\p{Zs}]+)élève(?:[\p{Zs}]+\(ine\))?)",
                r"[\p{Zs}\t]*:|cabinet)[\p{Zs}\t]*",
            ))
            .unwrap()
        });

        static NON_ENTITY: LazyLock<Regex> = LazyLock::new(|| {
            Regex::new(r"(?i)\b(?:dépôt[\p{Zs}]+principal|agence[\p{Zs}]+régionale)\b").unwrap()
        });
        static DOCK: LazyLock<Regex> =
            LazyLock::new(|| Regex::new(r"(?i)\bquai[\p{Zs}]+n[°º][\p{Zs}]*[0-9]{1,3}\b").unwrap());
        static REGISTER: LazyLock<Regex> = LazyLock::new(|| {
            Regex::new(r"(?i)[—–][\p{Zs}]*(?<v>Compte)[\p{Zs}]+[a-z0-9][a-z0-9_.-]{1,62}[a-z0-9][\p{Zs}]+[—–][\p{Zs}]*Dernière[\p{Zs}]+connexion\b").unwrap()
        });
        let mut spans = Vec::new();
        // An explicitly labelled dotted mobile with a verified dash-only
        // continuation can end as "29." on its own line. Keep the final dot,
        // but do not mistake those two digits for a numbered heading.
        let dash_phone_ends: Vec<_> = rules::dash_wrapped_phone_values(text)
            .map(|value| value.span.end)
            .collect();
        for pattern in [&*ORDINAL, &*LABEL] {
            for capture in pattern.captures_iter(text) {
                let value = capture.name("v").expect("protected range");
                if value.as_str().len() == 3
                    && value.as_str().ends_with('.')
                    && value.as_str().as_bytes()[..2]
                        .iter()
                        .all(u8::is_ascii_digit)
                    && dash_phone_ends.binary_search(&(value.end() - 1)).is_ok()
                    && text[value.end()..]
                        .split(['\r', '\n'])
                        .next()
                        .is_some_and(|tail| tail.trim().is_empty())
                {
                    continue;
                }
                // A bare cabinet role at the start of a line needs a following name.
                if value.as_str().eq_ignore_ascii_case("cabinet") {
                    let tail = &text[value.end()..];
                    let trimmed = tail.trim_start_matches(|c: char| {
                        c.is_whitespace() && !matches!(c, '\r' | '\n')
                    });
                    if tail.len() == trimmed.len() || !trimmed.starts_with(char::is_uppercase) {
                        continue;
                    }
                }
                spans.push(ByteSpan {
                    start: value.start(),
                    end: value.end(),
                });
            }
        }
        for value in monetary_spans(text) {
            let mut start = value.start;
            // The proof applies only to the monetary exclusion, never to any
            // other structural guard, and keeps the remaining amount reserved.
            for iban in iban_splits
                .iter()
                .filter(|iban| iban.start < value.end && value.start < iban.end)
            {
                if start < iban.start {
                    spans.push(ByteSpan {
                        start,
                        end: iban.start,
                    });
                }
                start = start.max(iban.end);
            }
            if start < value.end {
                spans.push(ByteSpan {
                    start,
                    end: value.end,
                });
            }
        }
        spans.extend(NON_ENTITY.find_iter(text).map(|item| ByteSpan {
            start: item.start(),
            end: item.end(),
        }));
        // A numbered loading dock is a reference in prose, not a town.
        // Leave a street address such as "12 quai n° 4, …" analyzable.
        spans.extend(
            DOCK.find_iter(text)
                .filter(|item| {
                    let line = text[..item.start()]
                        .rsplit(['\r', '\n', '\t'])
                        .next()
                        .unwrap_or("");
                    !line.trim_end().ends_with(|c: char| c.is_ascii_digit())
                })
                .map(|item| ByteSpan {
                    start: item.start(),
                    end: item.end(),
                }),
        );
        spans.extend(REGISTER.captures_iter(text).map(|captures| {
            let item = captures.name("v").unwrap();
            ByteSpan {
                start: item.start(),
                end: item.end(),
            }
        }));
        let mut start = 0;
        for line in text.split_inclusive('\n') {
            let row = line.trim_end_matches(['\r', '\n']);
            spans.extend(tabular_header_labels(row).into_iter().map(|span| ByteSpan {
                start: start + span.start,
                end: start + span.end,
            }));
            start += line.len();
        }
        spans.sort_unstable();
        let mut merged: Vec<ByteSpan> = Vec::with_capacity(spans.len());
        for span in spans {
            if let Some(last) = merged.last_mut()
                && span.start <= last.end
            {
                last.end = last.end.max(span.end);
            } else {
                merged.push(span);
            }
        }
        Self(merged)
    }

    pub(super) fn overlaps(&self, span: ByteSpan) -> bool {
        let next = self
            .0
            .partition_point(|protected| protected.end <= span.start);
        self.0
            .get(next)
            .is_some_and(|protected| protected.start < span.end)
    }
}

/// Two different field names, in a short textual row with at least three
/// cells, identify a header without assuming every TSV block has one.
pub(super) fn tabular_header_labels(row: &str) -> Vec<ByteSpan> {
    if !row.contains('\t') {
        return Vec::new();
    }
    let mut fields = 0;
    let mut offset = 0;
    let mut spans = Vec::new();
    let mut labels = std::collections::BTreeSet::new();
    for cell in row.split('\t') {
        let field = cell.trim();
        if field.is_empty()
            || field.chars().count() > 64
            || field.chars().any(|c| {
                !c.is_alphabetic()
                    && !c.is_whitespace()
                    && !matches!(c, '°' | 'º' | '-' | '/' | '.' | '’' | '\'' | '&')
            })
        {
            return Vec::new();
        }
        fields += 1;
        let label = canonical(field);
        if matches!(
            label.as_str(),
            "nom"
                | "nom complet"
                | "prénom"
                | "fonction"
                | "rôle"
                | "poste"
                | "société"
                | "organisation"
                | "entreprise"
                | "entreprise de transport"
                | "conducteur"
                | "courriel"
                | "e-mail"
                | "téléphone"
                | "mobile"
                | "ville"
                | "ville de rattachement"
                | "commune"
                | "localité"
                | "adresse"
                | "adresse postale"
                | "identifiant élève"
                | "identifiant national élève"
                | "identifiant national de l'élève"
                | "ine"
                | "immatriculation"
                | "plaque"
                | "plaque d\x27immatriculation"
                | "zone d'intervention"
                | "n° facture"
                | "montant ttc"
                | "date d'émission"
                | "statut"
                | "contact validateur"
                | "iban"
        ) {
            labels.insert(label);
            spans.push(ByteSpan {
                start: offset,
                end: offset + cell.len(),
            });
        }
        offset += cell.len() + 1;
    }
    if fields >= 3 && labels.len() >= 2 {
        spans
    } else {
        Vec::new()
    }
}
