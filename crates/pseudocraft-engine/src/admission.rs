use crate::{Document, Mention, Span};

/// Independent document cues; a code is not learned from detector outputs.
pub(crate) struct LegalContext<'a> {
    text: &'a str,
    line_starts: Vec<usize>,
    exhibit_codes: std::collections::BTreeSet<&'a str>,
}

impl<'a> LegalContext<'a> {
    pub(crate) fn new(text: &'a str) -> Self {
        let exhibit_codes = text
            .lines()
            .filter_map(|line| {
                let (prefix, token) = line.trim().rsplit_once(char::is_whitespace)?;
                let prefix = prefix.trim_end().to_lowercase();
                (matches!(prefix.as_str(), "pièce" | "pièce n°" | "pièce nº")
                    && exhibit_code(token))
                .then_some(token)
            })
            .collect();
        let mut line_starts = vec![0];
        line_starts.extend(text.match_indices('\n').map(|(i, _)| i + 1));
        Self {
            text,
            line_starts,
            exhibit_codes,
        }
    }

    pub(crate) fn is_exhibit_reference(&self, doc: &Document, span: Span) -> bool {
        let Ok(value) = doc.slice(span) else {
            return false;
        };
        if !self.exhibit_codes.contains(value) {
            return false;
        }
        let left = &doc.text()[..span.start];
        if !left.ends_with([' ', '\t', '\u{a0}', '\u{202f}'])
            || doc.text()[span.end..]
                .chars()
                .next()
                .is_some_and(|c| c.is_alphanumeric() || matches!(c, '-' | '_' | '/'))
        {
            return false;
        }
        let Some(line) = left.rsplit('\n').next() else {
            return false;
        };
        let prefix: Vec<_> = line
            .split_whitespace()
            .rev()
            .take(3)
            .map(str::to_lowercase)
            .collect();
        // “Repère” or “cote” alone is too weak. The same code must be
        // declared as an exhibit in this text, without lexical propagation.
        matches!(
            prefix.first().map(String::as_str),
            Some("repère" | "cote" | "pièce")
        ) || matches!(prefix.as_slice(), [number, piece, ..]
                if matches!(number.as_str(), "n°" | "nº") && piece == "pièce")
    }
}

/// Evidence is a source span, not a second vote from the model.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct DocumentaryEvidence {
    pub span: Span,
    pub role: DocumentaryRole,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DocumentaryRole {
    ActDate,
    ScheduledProcedureDate,
    AllocatedAmount,
    TechnicalRecordDate,
    CalendarLinkedDate,
}

impl LegalContext<'_> {
    fn line_context(&self, span: Span) -> Option<(usize, &str, &str)> {
        let start = *self.line_starts.get(
            self.line_starts
                .partition_point(|&i| i <= span.start)
                .checked_sub(1)?,
        )?;
        let left = self.text.get(start..span.start)?;
        let right = self.text.get(span.end..)?.split('\n').next()?;
        Some((start, left, right))
    }

    pub(crate) fn structural_role(
        &self,
        doc: &Document,
        m: &Mention,
    ) -> Option<crate::PreservationReason> {
        use crate::PreservationReason::*;
        let (start, left, right) = self.line_context(m.span)?;
        let before = left.rsplit(['.', ';', '!', '?']).next()?;
        let after = right.split(['.', ';', '!', '?']).next()?;
        let nearby = words(before).into_iter().chain(words(after));
        let sensitive_holder = nearby.clone().any(|w| {
            matches!(
                w.as_str(),
                "personnel"
                    | "personnelle"
                    | "identifiant"
                    | "matricule"
                    | "salarié"
                    | "salariée"
                    | "expiration"
                    | "expire"
                    | "iban"
                    | "mixte"
                    | "divers"
                    | "adresse"
                    | "domicile"
                    | "bancaire"
                    | "carte"
            )
        });
        let explicit = if exhibit_heading(doc, m) {
            ExplicitExhibitHeading
        } else if self.is_exhibit_reference(doc, m.span) {
            DocumentedExhibitReference
        } else if explicit_department_code(doc, m) {
            ExplicitDepartmentCode
        } else if explicit_folio_index(doc, m) {
            ExplicitFolioIndex
        } else {
            return None;
        };
        // Exact page headings and exhibit registrations are distinct from
        // inline references. In prose, an alternative personal role blocks.
        let heading = matches!(explicit, ExplicitExhibitHeading)
            || matches!(explicit, ExplicitFolioIndex)
                && left.trim().eq_ignore_ascii_case("folio")
                && (right.trim().is_empty() || right.trim_start().starts_with(['-', '–', '—']));
        if (sensitive_holder && !heading)
            || !m.categories.iter().all(|c| match explicit {
                ExplicitExhibitHeading | DocumentedExhibitReference => matches!(
                    c.as_str(),
                    "sensitive_account_id" | "account_id" | "employee_id"
                ),
                ExplicitDepartmentCode => matches!(
                    c.as_str(),
                    "postcode"
                        | "postal_code"
                        | "state"
                        | "state_or_region"
                        | "document_id"
                        | "id"
                        | "employee_id"
                        | "sensitive_account_id"
                        | "account_id"
                ),
                ExplicitFolioIndex => {
                    matches!(c.as_str(), "date" | "card_expiry" | "document_date")
                }
                _ => false,
            })
            || (m.categories.iter().any(|c| c == "card_expiry") && !heading)
            || (heading && doc.text()[start..m.span.start].contains(['\t', '|']))
        {
            return None;
        }
        Some(explicit)
    }

    pub(crate) fn value_role(
        &self,
        doc: &Document,
        mention: &Mention,
    ) -> Option<DocumentaryEvidence> {
        let (start, left, right) = self.line_context(mention.span)?;
        if !left.ends_with(char::is_whitespace)
            || right.starts_with(|c: char| {
                c.is_alphanumeric() || matches!(c, '/' | '-' | '_' | '€' | '%')
            })
            || right.starts_with(|c: char| {
                !c.is_whitespace() && !matches!(c, '.' | ',' | ';' | ':' | ')' | ']' | '»')
            })
        {
            return None;
        }
        // Scope the relationship to the current clause. Periods in abbreviations
        // inside the left context are conservative boundaries, not separators
        // inside the prospective value.
        let left_clause = left.rsplit(['.', ';', '!', '?']).next()?;
        let right_clause = right.split(['.', ';', '!', '?']).next()?;
        let left_tokens = words(left_clause);
        let right_tokens = words(right_clause);
        let personal = |w: &String| {
            matches!(
                w.as_str(),
                "naissance"
                    | "né"
                    | "née"
                    | "nés"
                    | "nées"
                    | "décès"
                    | "mariage"
                    | "médical"
                    | "médicale"
                    | "consultation"
                    | "hospitalisation"
                    | "soins"
                    | "examen clinique"
                    | "traitement"
                    | "obstétrical"
                    | "bénéficiaire"
                    | "familial"
                    | "familiale"
                    | "patient"
                    | "salaire"
                    | "salaires"
                    | "rémunération"
                    | "indemnité"
                    | "indemnités"
                    | "pension"
                    | "allocation"
                    | "compte"
                    | "iban"
                    | "paie"
                    | "personnel"
                    | "individuel"
                    | "individuelle"
            )
        };
        if left_tokens.iter().chain(&right_tokens).any(personal) {
            return None;
        }
        let value = doc.slice(mention.span).ok()?;
        let tail: Vec<_> = left_tokens
            .iter()
            .rev()
            .take(6)
            .map(String::as_str)
            .collect();
        let role = match mention.categories.as_slice() {
            [c] if matches!(c.as_str(), "date" | "document_date" | "transaction_date")
                && civil_date(value) =>
            {
                match tail.as_slice() {
                    ["du", noun, ..]
                        if matches!(
                            *noun,
                            "rapport"
                                | "avis"
                                | "ordonnance"
                                | "jugement"
                                | "arrêt"
                                | "loi"
                                | "décret"
                                | "version"
                                | "fiche"
                                | "procès-verbal"
                                | "circulaire"
                        ) =>
                    {
                        DocumentaryRole::ActDate
                    }
                    [
                        "du",
                        "datée" | "daté",
                        "copie" | "projet" | "rapport" | "avis" | "document" | "jugement",
                        ..,
                    ] => DocumentaryRole::ActDate,
                    ["le" | "au", "prévue" | "prévu" | "fixée" | "fixé", noun, ..]
                        if matches!(
                            *noun,
                            "audience" | "contre-épreuve" | "expertise" | "contrôle" | "délibéré"
                        ) =>
                    {
                        DocumentaryRole::ScheduledProcedureDate
                    }
                    ["du", "audience" | "délibéré", ..] => {
                        DocumentaryRole::ScheduledProcedureDate
                    }
                    [
                        "le",
                        "relevée" | "relevé" | "mesurée" | "mesuré",
                        "valeur" | "mesure" | "pression" | "température",
                        ..,
                    ] if left_tokens.iter().any(|w| {
                        matches!(
                            w.as_str(),
                            "avis" | "rapport" | "expertise" | "procès-verbal"
                        )
                    }) =>
                    {
                        DocumentaryRole::TechnicalRecordDate
                    }
                    [
                        "le",
                        "rapporté" | "consigné" | "relevé",
                        "événement" | "incident" | "constat",
                        ..,
                    ] if right_tokens.windows(2).any(|w| {
                        matches!(
                            (w[0].as_str(), w[1].as_str()),
                            (
                                "un" | "une" | "du" | "des",
                                "essai" | "essais" | "contrôle" | "chantier"
                            )
                        )
                    }) =>
                    {
                        DocumentaryRole::TechnicalRecordDate
                    }
                    ["du", "repère" | "jalon" | "créneau", ..]
                        if calendar_reference(&right_tokens) =>
                    {
                        DocumentaryRole::CalendarLinkedDate
                    }
                    ["du", "celui" | "celle", ..]
                        if left_tokens
                            .iter()
                            .any(|w| matches!(w.as_str(), "repère" | "jalon" | "créneau"))
                            && let Some(previous) = calendar_antecedent(left_clause)
                            && !previous.is_empty() =>
                    {
                        DocumentaryRole::CalendarLinkedDate
                    }
                    _ => composition_date_role(left_clause, right_clause)?,
                }
            }
            [c] if c == "monetary_amount" && money(value) => {
                let next: Vec<_> = right_tokens.iter().take(7).map(String::as_str).collect();
                match (tail.as_slice(), next.as_slice()) {
                    (
                        ["de", "poste" | "montant" | "prix" | "coût" | "total", ..],
                        ["figure" | "apparaît" | "est", ..],
                    ) if next
                        .iter()
                        .any(|w| matches!(*w, "lot" | "budget" | "barème"))
                        && !right_tokens.iter().take(7).any(|w| {
                            matches!(
                                w.as_str(),
                                "son" | "sa" | "ses" | "versé" | "versée" | "dû" | "due"
                            )
                        }) =>
                    {
                        DocumentaryRole::AllocatedAmount
                    }
                    (["à" | "de", "public" | "collectif", "tarif" | "budget", ..], _) => {
                        DocumentaryRole::AllocatedAmount
                    }
                    (["de", "poste" | "prix" | "coût" | "montant" | "total", ..], _)
                        if next.iter().any(|w| {
                            matches!(
                                *w,
                                "imputé"
                                    | "imputée"
                                    | "affecté"
                                    | "affectée"
                                    | "inscrit"
                                    | "inscrite"
                            )
                        }) && right_tokens.windows(2).any(|w| {
                            matches!(
                                (w[0].as_str(), w[1].as_str()),
                                ("au" | "du" | "par", "lot" | "barème")
                                    | ("budget", "collectif" | "public")
                            )
                        }) && !right_tokens.iter().any(|w| {
                            matches!(
                                w.as_str(),
                                "son" | "sa" | "ses" | "versé" | "versée" | "dû" | "due"
                            )
                        }) =>
                    {
                        DocumentaryRole::AllocatedAmount
                    }
                    _ => return None,
                }
            }
            _ => return None,
        };
        let from = start + left.len() - left_clause.len();
        let to = mention.span.end + right_clause.len();
        Some(DocumentaryEvidence {
            span: doc.span(from, to).ok()?,
            role,
        })
    }
}

/// Closed grammatical relation between a civil date and an explicit
/// instrument or procedural event. No free-text skipping: the event and
/// its predicate must be in the same clause, without a second attachment.
fn composition_date_role(left: &str, right: &str) -> Option<DocumentaryRole> {
    fn predicate(tokens: &[String], participle: bool) -> Option<DocumentaryRole> {
        let tokens: Vec<_> = tokens.iter().map(String::as_str).collect();
        let body = match tokens.as_slice() {
            [
                "le" | "la" | "l" | "un" | "une" | "ce" | "cet" | "cette",
                rest @ ..,
            ] => rest,
            rest => rest,
        };
        use DocumentaryRole::*;
        match body {
            [noun, verb] | [noun, "a", "été", verb] | [noun, "est", verb]
                if matches!(
                    (*noun, *verb),
                    ("jugement" | "arrêt", "rendu" | "prononcé")
                        | ("ordonnance", "rendue" | "prononcée")
                        | ("loi", "promulguée" | "publiée")
                        | ("décret", "publié" | "édicté")
                ) && (body.len() != 2 || participle) =>
            {
                Some(ActDate)
            }
            [
                "tribunal" | "cour" | "juridiction",
                "a",
                "rendu" | "prononcé",
                det,
                noun,
            ] if matches!(
                (*det, *noun),
                ("le" | "son" | "un", "jugement" | "arrêt")
                    | ("l" | "son" | "une", "ordonnance")
                    | ("l", "arrêt")
            ) =>
            {
                Some(ActDate)
            }
            ["audience" | "délibéré", "se", "tiendra" | "tient"]
            | ["audience" | "délibéré", "a", "eu", "lieu"]
            | ["audience" | "délibéré", "aura", "lieu"]
            | ["audience", "s", "est", "tenue"]
            | ["délibéré", "s", "est", "tenu"] => Some(ScheduledProcedureDate),
            _ => None,
        }
    }

    fn plain(text: &str) -> bool {
        text.chars()
            .all(|c| c.is_alphabetic() || c.is_whitespace() || matches!(c, '\'' | '’'))
    }

    let left = left.trim();
    let right = right.trim();
    if plain(left) && right.is_empty() {
        let words = words(left);
        if let [body @ .., "le"] = words
            .iter()
            .map(String::as_str)
            .collect::<Vec<_>>()
            .as_slice()
        {
            return predicate(&words[..body.len()], true);
        }
    }

    // Framing the same proposition by fronting the date requires an actual
    // comma and a finite predicate. A bare date never gets a role.
    if left.eq_ignore_ascii_case("le")
        && let Some(clause) = right.strip_prefix(',')
        && plain(clause)
    {
        return predicate(&words(clause), false);
    }
    None
}

fn calendar_reference(tokens: &[String]) -> bool {
    tokens
        .iter()
        .take(6)
        .any(|w| matches!(w.as_str(), "calendrier" | "échéancier" | "planning"))
        && tokens.first().is_some_and(|verb| {
            matches!(
                verb.as_str(),
                "prévu" | "prévue" | "inscrit" | "inscrite" | "porté" | "portée" | "fixé" | "fixée"
            )
        })
}

/// An anaphor can inherit the documentary role only within the same
/// coordinated clause, with a unique, immediately preceding antecedent.
fn calendar_antecedent(left: &str) -> Option<&str> {
    let (near, anaphor) = left.rsplit_once(',')?;
    let (earlier, support) = near.rsplit_once(',')?;
    let tail = words(anaphor);
    if !matches!(tail.as_slice(),[and, this, of] if and=="et" && matches!(this.as_str(),"celui"|"celle") && of=="du")
        || !calendar_reference(&words(support))
    {
        return None;
    }
    let (_, date) = earlier.rsplit_once(" du ")?;
    civil_date(date.trim()).then_some(date)
}

fn words(text: &str) -> Vec<String> {
    text.split(|c: char| !c.is_alphabetic() && c != '-')
        .filter(|s| !s.is_empty())
        .map(str::to_lowercase)
        .collect()
}

fn civil_date(value: &str) -> bool {
    use std::str::FromStr;
    let valid = |d: &str, m: &str, y: &str| {
        if y.len() != 4 || !y.bytes().all(|b| b.is_ascii_digit()) {
            return false;
        }
        let Ok(year) = u32::from_str(y) else {
            return false;
        };
        let month = match m.to_lowercase().as_str() {
            "janvier" => 1,
            "février" => 2,
            "mars" => 3,
            "avril" => 4,
            "mai" => 5,
            "juin" => 6,
            "juillet" => 7,
            "août" => 8,
            "septembre" => 9,
            "octobre" => 10,
            "novembre" => 11,
            "décembre" => 12,
            _ if m.len() <= 2 && m.bytes().all(|b| b.is_ascii_digit()) => {
                u32::from_str(m).unwrap_or(0)
            }
            _ => 0,
        };
        let days = match month {
            2 if year.is_multiple_of(4)
                && (!year.is_multiple_of(100) || year.is_multiple_of(400)) =>
            {
                29
            }
            2 => 28,
            4 | 6 | 9 | 11 => 30,
            1..=12 => 31,
            _ => 0,
        };
        (d == "1er"
            || (d.len() <= 2
                && d.bytes().all(|b| b.is_ascii_digit())
                && u32::from_str(d).is_ok_and(|day| (1..=days).contains(&day))))
            && days > 0
    };
    let parts: Vec<_> = value.split_whitespace().collect();
    if let [d, m, y] = parts.as_slice() {
        return valid(d, m, y);
    }
    for separator in ['/', '-', '.'] {
        let parts: Vec<_> = value.split(separator).collect();
        if let [d, m, y] = parts.as_slice() {
            return if d.len() == 4 {
                valid(y, m, d)
            } else {
                valid(d, m, y)
            };
        }
    }
    false
}

fn money(value: &str) -> bool {
    let Some(value) = ["€", " EUR", " euros", " euro"]
        .iter()
        .find_map(|s| value.strip_suffix(s))
    else {
        return false;
    };
    let value = value.trim_end_matches([' ', '\u{a0}', '\u{202f}']);
    let (main, fraction) = value
        .split_once(',')
        .map_or((value, None), |(a, b)| (a, Some(b)));
    if fraction.is_some_and(|s| s.len() != 2 || !s.bytes().all(|b| b.is_ascii_digit())) {
        return false;
    }
    let mut groups = main.split([' ', '\u{a0}', '\u{202f}']);
    let digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    groups.next().is_some_and(digits) && groups.all(|s| s.len() == 3 && digits(s))
}

fn exhibit_code(value: &str) -> bool {
    let Some((series, number)) = value.split_once('-') else {
        return false;
    };
    (1..=4).contains(&series.len())
        && series.bytes().all(|c| c.is_ascii_uppercase())
        && (1..=4).contains(&number.len())
        && number.bytes().all(|c| c.is_ascii_digit())
}

/// Recognize a self-contained heading like "Pièce AB-123". A generic
/// "repère", a phrase about an identity document, or prose in which the code
/// has another possible meaning does not establish a public exhibit number.
pub(crate) fn exhibit_heading(doc: &Document, mention: &Mention) -> bool {
    let Span { start, end } = mention.span;
    let prefix = doc.text()[..start]
        .rsplit('\n')
        .next()
        .unwrap_or_default()
        .trim()
        .to_lowercase();
    let suffix = doc.text()[end..].split('\n').next().unwrap_or_default();
    if !matches!(prefix.as_str(), "pièce" | "pièce n°" | "pièce nº") || !suffix.trim().is_empty()
    {
        return false;
    }
    let Ok(value) = doc.slice(mention.span) else {
        return false;
    };
    exhibit_code(value)
}

/// A short code explicitly designated as a department is not a postcode.
pub(crate) fn explicit_department_code(doc: &Document, mention: &Mention) -> bool {
    let Span { start, end } = mention.span;
    let Some(prefix) = doc.text().get(..start) else {
        return false;
    };
    // Require the label on the same line and separated from the code.
    if !prefix.ends_with([' ', '\t', '\u{a0}', '\u{202f}']) {
        return false;
    }
    let left = words(
        prefix
            .rsplit('\n')
            .next()
            .unwrap_or_default()
            .rsplit(['.', ';', '!', '?'])
            .next()
            .unwrap_or_default(),
    );
    let right = words(
        doc.text()[end..]
            .split(['\n', '.', ';', '!', '?'])
            .next()
            .unwrap_or_default(),
    );
    let suffix: Vec<_> = left.iter().rev().take(2).map(String::as_str).collect();
    let department_column = matches!(suffix.as_slice(), ["numéro" | "code", ..]) && {
        let r: Vec<_> = right.iter().map(String::as_str).collect();
        matches!(
            r.as_slice(),
            [
                "est",
                "imprimé" | "inscrit" | "reporté",
                "dans",
                "la",
                "colonne",
                "du",
                "département",
                ..
            ] | [
                "figure" | "apparaît",
                "dans",
                "la",
                "colonne",
                "du",
                "département",
                ..
            ] | [
                "figure" | "apparaît" | "est",
                "en",
                "colonne",
                "département",
                ..
            ]
        )
    };
    if !department_column
        && !matches!(
            suffix.as_slice(),
            ["département", ..] | ["départemental", "code"]
        )
    {
        return false;
    }
    if doc.text()[end..]
        .chars()
        .next()
        .is_some_and(|c| c.is_alphanumeric() || matches!(c, '-' | '_' | '\u{200c}' | '\u{200d}'))
    {
        return false;
    }
    doc.slice(mention.span).is_ok_and(|code| {
        matches!(code, "2A" | "2B") || (code.len() == 2 && code.bytes().all(|c| c.is_ascii_digit()))
    })
}

/// Recover a single upper-case initial attached to an already admitted surname.
/// No lexical search or cross-occurrence identity inference is involved.
pub(crate) fn initial_before_surname(doc: &Document, surname: Span) -> Option<Span> {
    let value = doc.slice(surname).ok()?;
    // Require a coherent surname surface, without spaces, digits or trailing
    // punctuation. Accents, hyphens and internal apostrophes are legitimate.
    if !value.starts_with(char::is_uppercase)
        || !value.ends_with(char::is_alphabetic)
        || !value
            .chars()
            .all(|c| c.is_alphabetic() || matches!(c, '-' | '\'' | '’'))
    {
        return None;
    }
    let left = doc.text().get(..surname.start)?;
    let trimmed = left.trim_end_matches([' ', '\t', '\u{a0}', '\u{202f}']);
    if trimmed.len() == left.len() {
        return None;
    }
    let after_initial = trimmed.strip_suffix('.')?;
    let (initial, ch) = after_initial.char_indices().next_back()?;
    if !ch.is_uppercase()
        || after_initial[..initial]
            .chars()
            .next_back()
            .is_some_and(|c| c.is_alphanumeric() || matches!(c, '-' | '_' | '.' | '\'' | '’'))
    {
        return None;
    }
    // The part being added must be exactly an initial, not a French civil title.
    if ch == 'M' {
        return None;
    }
    doc.span(initial, surname.end).ok()
}

/// A syntactically complete folio index is not a date merely because it
/// contains a slash. Require an explicit label and a plausible n/total.
pub(crate) fn explicit_folio_index(doc: &Document, mention: &Mention) -> bool {
    let Span { start, end } = mention.span;
    let left = &doc.text()[..start];
    if !left.ends_with([' ', '\t', '\u{a0}', '\u{202f}'])
        || left
            .rsplit('\n')
            .next()
            .and_then(|line| line.split_whitespace().next_back())
            .is_none_or(|word| !word.eq_ignore_ascii_case("folio"))
    {
        return false;
    }
    if doc.text()[end..].chars().next().is_some_and(|c| {
        c.is_alphanumeric() || matches!(c, '/' | '-' | '_' | '\u{200c}' | '\u{200d}')
    }) {
        return false;
    }
    let Some((number, total)) = doc.slice(mention.span).ok().and_then(|s| s.split_once('/')) else {
        return false;
    };
    let parse = |s: &str| {
        (s.len() <= 5 && s.bytes().all(|c| c.is_ascii_digit()))
            .then(|| s.parse::<u32>().ok())
            .flatten()
    };
    matches!((parse(number), parse(total)), (Some(n), Some(t)) if 0 < n && n <= t)
}

/// Honor only the exact, published, independent e-mail recognition result.
/// A neural label, an alternative, or an overlapping span is not equivalent.
/// Two competing boundaries for an inverted printed addressee. A geographic
/// reading of the first token is kept separately; the geometry step changes no category.
pub(crate) fn inverted_addressee(doc: &Document, left: Span, right: Span) -> Option<Span> {
    let source = doc.text();
    let gap = source.get(left.end..right.start)?;
    if gap.is_empty()
        || !gap
            .chars()
            .all(|c| matches!(c, ' ' | '\t' | '\u{a0}' | '\u{202f}'))
    {
        return None;
    }
    let surname = doc.slice(left).ok()?;
    let given = doc.slice(right).ok()?;
    if surname.split('-').count() < 2
        || !surname
            .split('-')
            .all(|part| !part.is_empty() && part.chars().all(char::is_uppercase))
        || !given.starts_with(char::is_uppercase)
        || !given.chars().skip(1).all(char::is_lowercase)
        || given.chars().count() < 2
    {
        return None;
    }
    let context = source.get(..left.start)?.rsplit('\n').next()?;
    let words: Vec<_> = context
        .split_whitespace()
        .rev()
        .take(2)
        .map(str::to_lowercase)
        .collect();
    if !matches!(words.as_slice(), [to, verb]
        if to == "à" && matches!(verb.as_str(), "transmis" | "transmise" | "remis" | "remise" |
            "adressé" | "adressée" | "notifié" | "notifiée"))
    {
        return None;
    }
    doc.span(left.start, right.end).ok()
}

/// Reclassify only an exactly bounded numeric card number backed by the pinned
/// independent card rule and a checksum. The source rule can be suppressed by
/// overlap; this uses it as corroboration, not as a second mention.
pub(crate) fn corroborated_payment_card(
    doc: &Document,
    mention: &Mention,
    native: &[crate::NativeEvidence<'_>],
) -> bool {
    if !matches!(mention.categories.as_slice(), [c] if c == "card_number") {
        return false;
    }
    let Ok(value) = doc.slice(mention.span) else {
        return false;
    };
    let mut digits = Vec::new();
    for byte in value.bytes() {
        if byte.is_ascii_digit() {
            digits.push(byte - b'0');
        } else if !matches!(byte, b' ' | b'-') {
            return false;
        }
    }
    if !(13..=19).contains(&digits.len()) || digits.iter().all(|n| *n == 0) {
        return false;
    }
    let sum: u32 = digits
        .into_iter()
        .rev()
        .enumerate()
        .map(|(i, n)| {
            let n = u32::from(n);
            if i % 2 == 0 {
                n
            } else {
                (n * 2) / 10 + (n * 2) % 10
            }
        })
        .sum();
    sum.is_multiple_of(10)
        && mention.native_evidence.iter().any(|&i| {
            let row = &native[i];
            row.observation.span == mention.span
                && row.observation.source == crate::Source::Rule
                && row.observation.label.as_deref() == Some("credit_debit_card")
                && row.effective_label.as_deref() == Some("credit_debit_card")
                && row.source_instance.as_deref() == Some("nemo-anonymizer.credit-debit-card.v1")
                && row.admission == "fallback_protected"
                && matches!(
                    row.arbitration.as_str(),
                    "published" | "suppressed_by_overlap"
                )
        })
}

/// Positive nominative syntax: a civil title followed by a plausible name.
/// An isolated title, role phrase, or joint clause is not a name. The title
/// itself is syntax and does not become part of the name's byte span.
pub(crate) fn titled_nominative(doc: &Document, span: Span) -> Option<Span> {
    let source = doc.slice(span).ok()?;
    let boundary = source.find([' ', '\t', '\u{a0}', '\u{202f}'])?;
    if !matches!(
        source[..boundary].to_lowercase().as_str(),
        "m." | "mme"
            | "mme."
            | "mlle"
            | "mlle."
            | "monsieur"
            | "madame"
            | "mademoiselle"
            | "me"
            | "me."
            | "maître"
    ) {
        return None;
    }
    let rest = source[boundary..].trim_start_matches([' ', '\t', '\u{a0}', '\u{202f}']);
    if rest.contains(['\n', '\r']) {
        return None;
    }
    let tokens: Vec<_> = rest.split_whitespace().collect();
    if !(1..=5).contains(&tokens.len())
        || !tokens
            .first()
            .is_some_and(|p| p.starts_with(char::is_uppercase))
        || !tokens
            .last()
            .is_some_and(|p| p.starts_with(char::is_uppercase) && p.chars().count() > 1)
    {
        return None;
    }
    for token in tokens {
        if matches!(
            token,
            "de" | "du" | "des" | "d'" | "d’" | "le" | "la" | "van" | "von"
        ) {
            continue;
        }
        let base = token.strip_suffix('.').unwrap_or(token);
        let initial = base.len() < token.len() && base.chars().count() == 1;
        if !base.starts_with(char::is_uppercase)
            || (!initial && base != token)
            || !base
                .chars()
                .all(|c| c.is_alphabetic() || matches!(c, '-' | '\'' | '’'))
        {
            return None;
        }
    }
    doc.span(span.end - rest.len(), span.end).ok()
}

/// Positive textual proof for a raw proposal: an explicit signature cue or
/// a strictly parsed civil title, plus a multi-part nominative shape.
/// The raw score is never consulted and a textual cue alone does not search.
pub(crate) fn nominal_document_corroboration(doc: &Document, span: Span) -> Option<Span> {
    let source = doc.slice(span).ok()?;
    if source.contains(['\n', '\r']) {
        return None;
    }
    let titled = titled_nominative(doc, span);
    let known = titled.unwrap_or(span);
    let label = doc.slice(known).ok()?;
    let tokens: Vec<_> = label.split_whitespace().collect();
    let mut significant = 0;
    for token in &tokens {
        if matches!(*token, "de" | "du" | "des" | "d'" | "d’" | "van" | "von") {
            continue;
        }
        let base = token.strip_suffix('.').unwrap_or(token);
        if !base.starts_with(char::is_uppercase)
            || !base
                .chars()
                .all(|c| c.is_alphabetic() || matches!(c, '-' | '\'' | '’'))
            || (base != *token && base.chars().count() != 1)
        {
            return None;
        }
        significant += 1;
    }
    if !(2..=4).contains(&significant)
        || !tokens
            .last()
            .is_some_and(|last| last.chars().count() > 2 && !last.ends_with('.'))
    {
        return None;
    }
    if titled.is_some() {
        return Some(known);
    }
    let context = doc.text().get(..span.start)?.rsplit('\n').next()?;
    let words: Vec<_> = context
        .split_whitespace()
        .rev()
        .take(2)
        .map(str::to_lowercase)
        .collect();
    let positive = matches!(words.as_slice(), [detail, role]
        if (role == "signature" && matches!(detail.as_str(), "de" | "réduite" | "abrégée" | "manuscrite"))
            || (detail == "par" && matches!(role.as_str(), "signé" | "signée")));
    positive.then_some(known)
}

#[cfg(test)]
mod roles_tests {
    use super::*;
    #[test]
    fn structural_role_needs_documentary_syntax_and_refuses_personal_uses() {
        for (text, value, label, expected) in [
            ("Pièce ZX-93\n", "ZX-93", "employee_id", true),
            (
                "Pièce ZX-93\nLe matricule du salarié correspond au repère ZX-93.",
                "ZX-93",
                "employee_id",
                false,
            ),
            ("Folio 03/09 – Répliques", "03/09", "card_expiry", true),
            (
                "Sur le folio 03/09, vérifier la date d’expiration de sa carte.",
                "03/09",
                "card_expiry",
                false,
            ),
            (
                "Le numéro 37 est imprimé dans la colonne du département.",
                "37",
                "employee_id",
                true,
            ),
            (
                "L’identifiant personnel 37 est imprimé dans la colonne mixte.",
                "37",
                "employee_id",
                false,
            ),
        ] {
            let doc = Document::new(text.into());
            let start = text.rfind(value).unwrap();
            let span = doc.span(start, start + value.len()).unwrap();
            let mut row = doc
                .observe(span, crate::Kind::Other, crate::Source::Neural, None)
                .unwrap();
            row.label = Some(label.into());
            assert_eq!(
                crate::analyze(&doc, &[row])
                    .unwrap()
                    .review_items()
                    .is_empty(),
                expected,
                "{text}"
            );
        }
    }

    #[test]
    fn procedural_predicate_composes_across_forms_and_resists_role_changes() {
        // Contrasts intentionally written without using any corpus examples.
        for value in ["7 avril 2027", "07/04/2027", "2027-04-07"] {
            for (pattern, expected) in [
                (
                    "Le jugement a été rendu le {}.",
                    Some(DocumentaryRole::ActDate),
                ),
                ("Jugement prononcé le {}.", Some(DocumentaryRole::ActDate)),
                (
                    "L’ordonnance est rendue le {}.",
                    Some(DocumentaryRole::ActDate),
                ),
                (
                    "Le {}, la loi a été promulguée.",
                    Some(DocumentaryRole::ActDate),
                ),
                (
                    "L'audience se tiendra le {}.",
                    Some(DocumentaryRole::ScheduledProcedureDate),
                ),
                (
                    "Le {}, l’audience s’est tenue.",
                    Some(DocumentaryRole::ScheduledProcedureDate),
                ),
                (
                    "La cour a rendu son arrêt le\u{00a0}{}.",
                    Some(DocumentaryRole::ActDate),
                ),
                (
                    "Le {}, la juridiction a rendu l’ordonnance.",
                    Some(DocumentaryRole::ActDate),
                ),
                ("La cliente a rendu son ordonnance le {}.", None),
                ("La cour a cité l’ordonnance le {}.", None),
                (
                    "Le jugement a été rendu le {}, jour de son accouchement.",
                    None,
                ),
                ("L’ordonnance a été signée le {}.", None),
                (
                    "L’audience s’est poursuivie après une rencontre le {}.",
                    None,
                ),
                ("Le {}, la mère a vu l’enfant.", None),
                ("Le {} le jugement est rendu.", None),
                ("Le jugement a été rendu le {} et le délibéré suit.", None),
                ("Le jugement, a été rendu le {}.", None),
                (
                    "Le décret est publié le {} à la suite de son embauche.",
                    None,
                ),
            ] {
                let text = pattern.replace("{}", value);
                let doc = Document::new(text.clone());
                let start = text.find(value).unwrap();
                let span = doc.span(start, start + value.len()).unwrap();
                let mut row = doc
                    .observe(span, crate::Kind::Other, crate::Source::Neural, None)
                    .unwrap();
                row.label = Some("date".into());
                let result = crate::analyze(&doc, &[row]).unwrap();
                assert_eq!(
                    result.mentions()[0].documentary_evidence.map(|p| p.role),
                    expected,
                    "{text}"
                );
            }
        }
    }

    #[test]
    fn related_values_do_not_inherit_personal_roles_or_cross_clauses() {
        for (text, value, category, expected) in [
            (
                "Le jalon du 4 mars 2024, inscrit au calendrier, et celui du 9 mars 2024, annoncé ensuite.",
                "9 mars 2024",
                "date",
                Some(DocumentaryRole::CalendarLinkedDate),
            ),
            (
                "Le jalon du 4 mars 2024, inscrit au calendrier, n’est pas celui du 9 mars 2024.",
                "9 mars 2024",
                "date",
                None,
            ),
            (
                "Le jalon du 4 mars 2024, inscrit au calendrier. Le rendez-vous du 9 mars 2024 est médical.",
                "9 mars 2024",
                "date",
                None,
            ),
            (
                "Un événement rapporté le 9 mars 2024 se rattache à un essai technique.",
                "9 mars 2024",
                "date",
                Some(DocumentaryRole::TechnicalRecordDate),
            ),
            (
                "Un événement rapporté le 9 mars 2024 se rattache à un essai de traitement.",
                "9 mars 2024",
                "date",
                None,
            ),
            (
                "Le montant de 85,00 € est comptabilisé puis imputé au lot 3.",
                "85,00 €",
                "monetary_amount",
                Some(DocumentaryRole::AllocatedAmount),
            ),
            (
                "Le montant de 85,00 € dû à une partie demeure hors du dispositif.",
                "85,00 €",
                "monetary_amount",
                None,
            ),
            (
                "Le montant de 85,00 € est imputé au lot mais versé sur son compte.",
                "85,00 €",
                "monetary_amount",
                None,
            ),
        ] {
            let doc = Document::new(text.into());
            let start = text.find(value).unwrap();
            let span = doc.span(start, start + value.len()).unwrap();
            let mut candidate = doc
                .observe(span, crate::Kind::Other, crate::Source::Neural, None)
                .unwrap();
            candidate.label = Some(category.into());
            let out = crate::analyze(&doc, &[candidate]).unwrap();
            assert_eq!(
                out.mentions()[0].documentary_evidence.map(|p| p.role),
                expected,
                "{text}"
            );
        }
    }

    #[test]
    fn role_requires_grammar_complete_value_and_no_personal_attribution() {
        let date = "29 février 2024";
        let amount = "1\u{202f}200,00 €";
        for (text, value, category, expected) in [
            (
                "Le projet de loi du 29 février 2024 applicable au litige",
                date,
                "date",
                Some(DocumentaryRole::ActDate),
            ),
            (
                "La date de naissance constatée par le jugement du 29 février 2024",
                date,
                "date",
                None,
            ),
            (
                "Le jugement du 29 février 2024 porte sur une consultation médicale",
                date,
                "date",
                None,
            ),
            (
                "L’audience fixée au 29 février 2024 ; elle est née le 4 mai 1970.",
                date,
                "date",
                Some(DocumentaryRole::ScheduledProcedureDate),
            ),
            (
                "L’audience fixée au 29 février 2024 ; elle est née le 4 mai 1970.",
                "4 mai 1970",
                "date",
                None,
            ),
            (
                "Le rapport du 31 février 2024.",
                "31 février 2024",
                "date",
                None,
            ),
            (
                "Le montant de 1\u{202f}200,00 € figure sous le lot 8.",
                amount,
                "monetary_amount",
                Some(DocumentaryRole::AllocatedAmount),
            ),
            (
                "Le salaire, d’un montant de 1\u{202f}200,00 € figure au budget.",
                amount,
                "monetary_amount",
                None,
            ),
            (
                "Le montant de 1\u{202f}200,00 € est versé sur son compte.",
                amount,
                "monetary_amount",
                None,
            ),
            (
                "L’indemnité individuelle, montant de 1\u{202f}200,00 € figure au budget.",
                amount,
                "monetary_amount",
                None,
            ),
            (
                "Le poste de 1\u{202f}200,00 € figure dans le relevé de paie.",
                amount,
                "monetary_amount",
                None,
            ),
        ] {
            let doc = Document::new(text.into());
            let start = text.find(value).unwrap();
            let span = doc.span(start, start + value.len()).unwrap();
            let mut candidate = doc
                .observe(span, crate::Kind::Other, crate::Source::Neural, None)
                .unwrap();
            candidate.label = Some(category.into());
            let analysis = crate::analyze(&doc, &[candidate]).unwrap();
            assert_eq!(
                analysis.mentions()[0].documentary_evidence.map(|p| p.role),
                expected,
                "{text}"
            );
        }
    }
}
