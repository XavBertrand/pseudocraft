//! Narrow lexical evidence, not export permission. The caller must reject
//! conflicts with independent protections and audit the source/observation.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum TemporalKind {
    Date,
    Age,
    Duration,
    Time,
    Period,
}

fn horizontal(c: char) -> bool {
    matches!(c, ' ' | '\u{a0}' | '\u{202f}')
}

fn number(s: &str, min: usize, max: usize) -> Option<u32> {
    (min <= s.len() && s.len() <= max && s.bytes().all(|b| b.is_ascii_digit()))
        .then(|| s.parse::<u32>().ok())?
}

fn calendar(day: u32, month: u32, year: u32) -> bool {
    if !(1583..=2199).contains(&year) || day == 0 {
        return false;
    }
    let leap = year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
    day <= match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if leap => 29,
        2 => 28,
        _ => 0,
    }
}

fn month(name: &str) -> Option<u32> {
    Some(match name {
        "janvier" => 1,
        "février" | "fevrier" => 2,
        "mars" => 3,
        "avril" => 4,
        "mai" => 5,
        "juin" => 6,
        "juillet" => 7,
        "août" | "aout" => 8,
        "septembre" => 9,
        "octobre" => 10,
        "novembre" => 11,
        "décembre" | "decembre" => 12,
        _ => return None,
    })
}

fn month_year(parts: &[&str]) -> bool {
    matches!(parts, [m, y] if month(m).zip(number(y, 4, 4)).is_some_and(|(m,y)| calendar(1,m,y)))
}

fn date(parts: &[&str], numeric: bool, short_year: bool) -> bool {
    if let [one] = parts {
        if !numeric {
            return false;
        }
        let mut iso = one.split('-');
        if let (Some(y), Some(m), Some(d), None) = (iso.next(), iso.next(), iso.next(), iso.next())
            && number(y, 4, 4)
                .zip(number(m, 2, 2))
                .zip(number(d, 2, 2))
                .is_some_and(|((y, m), d)| calendar(d, m, y))
        {
            return true;
        }
        let fields: Vec<_> = one.split('/').collect();
        if let [d, m, y] = fields.as_slice() {
            // Validate both plausible centuries, not infer the century.
            return number(d, 1, 2).zip(number(m, 1, 2)).is_some_and(|(d, m)| {
                number(y, 4, 4).is_some_and(|y| calendar(d, m, y))
                    || short_year
                        && number(y, 2, 2)
                            .is_some_and(|y| calendar(d, m, 1900 + y) && calendar(d, m, 2000 + y))
            });
        }
    }
    let [day, mon, year] = parts else {
        return false;
    };
    (if *day == "1er" {
        Some(1)
    } else {
        number(day, 1, 2)
    })
    .zip(month(mon))
    .zip(number(year, 4, 4))
    .is_some_and(|((d, m), y)| calendar(d, m, y))
}

fn clock(parts: &[&str], colon: bool) -> bool {
    let mins = |h: &str, m: &str| {
        number(h, 1, 2)
            .zip(number(m, 2, 2))
            .is_some_and(|(h, m)| h <= 23 && m <= 59)
    };
    let valid_hour = |h| number(h, 1, 2).is_some_and(|v| v <= 23);
    match parts {
        [one] => {
            one.split_once('h').is_some_and(|(h, m)| {
                if m.is_empty() {
                    valid_hour(h)
                } else {
                    mins(h, m)
                }
            }) || (colon && one.split_once(':').is_some_and(|(h, m)| mins(h, m)))
        }
        [h, "h"] => valid_hour(h),
        [h, "h", m] => mins(h, m),
        _ => false,
    }
}

fn ends_words(line: &str, endings: &[&str]) -> bool {
    endings.iter().any(|ending| {
        line.strip_suffix(ending).is_some_and(|head| {
            head.chars()
                .next_back()
                .is_none_or(|c| !c.is_alphanumeric() && c != '_')
        })
    })
}

fn identifier_word(word: &str) -> bool {
    matches!(
        word,
        "id" | "badge"
            | "nif"
            | "identifiant"
            | "identifiants"
            | "code"
            | "codes"
            | "matricule"
            | "article"
            | "série"
            | "numero"
            | "numéro"
            | "iban"
            | "nir"
            | "siret"
            | "siren"
            | "référence"
            | "références"
            | "compte"
            | "téléphone"
            | "courriel"
            | "email"
    )
}

fn words(s: &str) -> impl DoubleEndedIterator<Item = &str> {
    s.split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
}

fn identifier_context(left: &str, right: &str) -> bool {
    if ends_words(left.trim_end(), &["n°."]) {
        return true;
    }
    // A separate clause/field is not evidence that the date is its value.
    // Keep a colon or equals sign: both can bind the candidate to a field.
    let left = left
        .rsplit(['.', ';', '!', '?', ','])
        .next()
        .unwrap_or(left);
    // A delimited field heading can describe an identifier in several words,
    // e.g. "Code d'accès secret :". Do not search previous fields.
    if let Some(heading) = left.trim_end().strip_suffix([':', '=']) {
        let heading = heading.rsplit([':', '=']).next().unwrap_or(heading);
        if words(heading).take(9).count() <= 8 && words(heading).any(identifier_word) {
            return true;
        }
    }
    let right = right
        .split(['.', ';', '!', '?', ','])
        .next()
        .unwrap_or(right);
    let left = left.replace("n°", " numéro ");
    for w in words(&left).rev() {
        // "courriel du" is a documentary date marker, but not a reason to
        // discard an enclosing field such as "Identifiant : courriel du".
        if matches!(w, "courriel" | "email")
            && ends_words(left.trim_end(), &["courriel du", "email du"])
        {
            continue;
        }
        if identifier_word(w) {
            return true;
        }
        if !matches!(
            w,
            "le" | "la"
                | "les"
                | "du"
                | "de"
                | "des"
                | "d"
                | "l"
                | "est"
                | "sont"
                | "vaut"
                | "correspond"
                | "au"
                | "à"
                | "ce"
                | "cette"
                | "un"
                | "une"
                | "suivant"
                | "suivante"
                | "dossier"
                | "pièce"
                | "document"
                | "client"
                | "interne"
                | "administratif"
                | "bancaire"
                | "national"
                | "personnel"
                | "mail"
                | "courrier"
                | "affaire"
                | "âgé"
                | "âgée"
        ) {
            break;
        }
    }
    // A following label only vetoes when attached by grammar or explicit
    // apposition. A new reference elsewhere in the sentence does not bind.
    let right = right.trim_start();
    for prefix in [
        "(",
        "[",
        "est le ",
        "est la ",
        "correspond au ",
        "correspond à la ",
    ] {
        if let Some(tail) = right.strip_prefix(prefix) {
            return words(tail.trim_start().strip_prefix("de ").unwrap_or(tail))
                .next()
                .is_some_and(identifier_word)
                || tail.trim_start().starts_with("n°");
        }
    }
    false
}

/// `left` and `right` must be the full source slices adjacent to `fragment`.
pub(super) fn classify(fragment: &str, left: &str, right: &str) -> Option<TemporalKind> {
    classify_inner(fragment, left, right, false).ok()
}

#[cfg(feature = "identity-diagnostics")]
#[cfg(any(feature = "lexical-temporal-hybrid", test))]
pub(super) fn diagnostic(fragment: &str, left: &str, right: &str) -> &'static str {
    match classify_inner(fragment, left, right, true) {
        Ok(_) => "temporal_proof_verified",
        Err(code) => code,
    }
}

fn classify_inner(
    fragment: &str,
    left: &str,
    right: &str,
    explain: bool,
) -> Result<TemporalKind, &'static str> {
    use TemporalKind::*;
    if fragment.len() > 96
        || fragment.is_empty()
        || fragment.trim() != fragment
        || fragment
            .chars()
            .any(|c| c.is_whitespace() && !horizontal(c))
    {
        return Err("invalid_empty_mixed_or_non_horizontal_segment");
    }
    if left
        .chars()
        .next_back()
        .is_some_and(|c| !horizontal(c) && !matches!(c, '\n' | '\r' | '(' | '«'))
        || right.chars().next().is_some_and(|c| {
            !horizontal(c) && !matches!(c, '\n' | '\r' | '.' | ',' | ';' | ')' | '»')
        })
    {
        return Err("adjacent_boundaries_not_certified");
    }
    let l = left.rsplit(['\n', '\r']).next().unwrap_or_default().trim();
    let r = right.split(['\n', '\r']).next().unwrap_or_default().trim();
    // Reject excessive one-line OCR walls instead of repeatedly allocating
    // or treating a bounded prefix as representative of a mixed field.
    if l.len() > 2048 || r.len() > 2048 {
        return Err("context_line_exceeds_safe_bound");
    }
    let l = l.to_lowercase();
    let r = r.to_lowercase();
    if identifier_context(&l, &r) {
        return Err("identifier_context");
    }
    if r.starts_with(['/', '-', '_', '+', ':', '@'])
        || r.strip_prefix(['.', ',', ';'])
            .is_some_and(|s| s.starts_with(|c: char| c.is_alphanumeric()))
    {
        return Err("adjacent_identifier_or_mixed_tail");
    }
    let lowered = fragment.to_lowercase();
    let parts: Vec<_> = lowered
        .split(horizontal)
        .filter(|s| !s.is_empty())
        .collect();
    let temporal_time_cue = ends_words(&l, &["à", "vers", "heure :", "heure d'audience :"]);
    let short_date_cue = ends_words(
        &l,
        &[
            "née le",
            "né le",
            "date de naissance :",
            "date :",
            "date d'audience :",
            "audience du",
            "courriel du",
            "mail du",
            "courrier du",
            "lettre du",
            "email du",
            "pièce du",
            "annexe du",
            "jugement du",
            "ordonnance du",
            "arrêt du",
            "contrat du",
        ],
    );
    let month_cue = ends_words(
        &l,
        &[
            "en",
            "depuis",
            "au mois de",
            "mois de naissance :",
            "période :",
            "mois :",
        ],
    );
    if date(&parts, true, short_date_cue) || month_cue && month_year(&parts) {
        return Ok(Date);
    }
    if let Some((a, b)) = lowered
        .split_once(" au ")
        .or_else(|| lowered.split_once(" à "))
    {
        let pa: Vec<_> = a
            .strip_prefix("du ")
            .or_else(|| a.strip_prefix("de "))
            .unwrap_or(a)
            .split(horizontal)
            .filter(|s| !s.is_empty())
            .collect();
        let pb: Vec<_> = b.split(horizontal).filter(|s| !s.is_empty()).collect();
        // Full dates; numeric endpoints require a period marker beyond slashes.
        if date(&pa, true, false) && date(&pb, true, false)
            || (lowered.starts_with("de ") || ends_words(&l, &["de", "du", "période :"]))
                && month_year(&pa)
                && month_year(&pb)
            || (lowered.starts_with("de ") || ends_words(&l, &["de", "entre"]))
                && clock(&pa, true)
                && clock(&pb, true)
        {
            return Ok(Period);
        }
    }
    if clock(&parts, temporal_time_cue) && temporal_time_cue {
        return Ok(Time);
    }
    if let [count, unit] = parts.as_slice() {
        let n = number(count, 1, 3).ok_or("unsupported_temporal_shape_or_value")?;
        let age_cue = ends_words(&l, &["âgé de", "âgée de", "âge :", "âges :", "a", "avait"]);
        let duration_cue = ends_words(
            &l,
            &[
                "pendant",
                "durant",
                "depuis",
                "durée :",
                "délai de",
                "pour une durée de",
            ],
        );
        if matches!(*unit, "an" | "ans" | "mois") && age_cue && n <= 130 {
            return Ok(Age);
        }
        if matches!(
            *unit,
            "an" | "ans"
                | "mois"
                | "jour"
                | "jours"
                | "semaine"
                | "semaines"
                | "heure"
                | "heures"
                | "minute"
                | "minutes"
        ) && (duration_cue || !age_cue || !matches!(*unit, "an" | "ans" | "mois"))
            && n > 0
        {
            return Ok(Duration);
        }
    }
    if explain
        && (date(&parts, true, true)
            || month_year(&parts)
            || clock(&parts, true)
            || matches!(parts.as_slice(), [n,u] if number(n,1,3).is_some()
            && matches!(*u,"an"|"ans"|"mois"|"jour"|"jours"|"semaine"|"semaines"|"heure"|"heures"|"minute"|"minutes")))
    {
        Err("temporal_shape_without_required_context")
    } else {
        Err("unsupported_temporal_shape_or_value")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(feature = "identity-diagnostics")]
    #[test]
    fn refusal_headings_are_diagnostic_only() {
        for (f, l, r, expected) in [
            (
                "12/04/20",
                "",
                ".",
                "temporal_shape_without_required_context",
            ),
            (
                "12 mars 2040",
                "Code du dossier : ",
                ".",
                "identifier_context",
            ),
            (
                "12 mars 2040",
                "Audience publique du ",
                ":",
                "adjacent_boundaries_not_certified",
            ),
            (
                "31 avril 2040",
                "Date : ",
                ".",
                "unsupported_temporal_shape_or_value",
            ),
            (
                "12 mars\n2040",
                "Date : ",
                ".",
                "invalid_empty_mixed_or_non_horizontal_segment",
            ),
        ] {
            assert_eq!(classify(f, l, r), None);
            assert_eq!(diagnostic(f, l, r), expected);
        }
    }

    #[test]
    fn exact_french_dates_age_duration_time_and_period() {
        use TemporalKind::*;
        for (f, l, r, k) in [
            ("12 mars 1990", "née le ", ".", Date),
            ("29/02/2000", "Date de naissance : ", "\n", Date),
            ("1er\u{202f}août\u{a0}2024", "Audience du ", ".", Date),
            ("7 ans", "âgée de ", ".", Age),
            ("12/03/90", "courriel du ", ".", Date),
            ("12/03/90", "pièce du ", ".", Date),
            ("mars 1990", "en ", ".", Date),
            ("de mars 1990 à avril 1991", "Applicable ", ".", Period),
            ("7 ans", "elle avait ", ".", Age),
            ("3 mois", "pendant ", ".", Duration),
            ("14 h 05", "Audience à ", ".", Time),
            ("09:45", "Audience à ", ".", Time),
            (
                "du 1er août 2024 au 3 août 2024",
                "Applicable ",
                ".",
                Period,
            ),
            ("de 09:00 à 09:30", "Disponible ", ".", Period),
        ] {
            assert_eq!(classify(f, l, r), Some(k), "{f:?}");
        }
    }
    #[test]
    fn lexical_full_date_and_measure_do_not_require_a_contextual_marker() {
        use TemporalKind::*;
        for (f, l, r, k) in [
            ("12/03/1990", "", ".", Date),
            ("2024-02-29", "", ".", Date),
            ("7 jours", "elle avait ", ".", Duration),
            ("12 mars 1990", "La référence a été envoyée le ", ".", Date),
            ("29/02/2000", "Référence 123 ; ", " ; référence 456", Date),
            ("16 ans", "", ".", Duration),
            ("3 mois", "", ".", Duration),
            ("12 jours", "", ".", Duration),
        ] {
            assert_eq!(classify(f, l, r), Some(k), "{f:?}");
        }
        for (f, l, r) in [
            ("12/03/1990", "Code interne du dossier = ", "."),
            ("12/03/1990", "Code d’accès secret : ", "."),
            ("12 mars 1990", "N°. ", "."),
            ("12 mars 1990", "", " (référence)"),
            ("12 mars 1990", "Le numéro de dossier est le ", "."),
            ("12 mars 1990", "IBAN du client : ", "."),
            ("12/03/90", "", "."),
            ("30/02/1990", "", "."),
            ("3 m", "", "."),
            ("3 mois / 282-99", "", "."),
        ] {
            assert_eq!(classify(f, l, r), None, "{f:?}");
        }
    }
    #[test]
    fn malformed_partial_or_identifier_shaped_fragments_stay_unclassified() {
        for (f, l, r) in [
            ("2023-02-29", "née le ", "."),
            ("20240812", "date : ", "."),
            ("2024", "date : ", "."),
            ("12/03/90", "le ", "."),
            ("12/03/90", "identifiant : courriel du ", "."),
            ("29/02/00", "pièce du ", "."),
            ("mars 1990", "Référence ", "."),
            ("29/02/1900", "née le ", "."),
            ("31 avril 1990", "née le ", "."),
            ("12/03/1990", "Le code de la pièce est le ", "."),
            ("12 mars 1990", "Référence : ", "."),
            ("12 mars 1990", "N° ", "."),
            ("12 mars 1990", "Date : ", ".txt"),
            ("12 mars 1990", "Le matricule du dossier est ", "."),
            ("12 mars 1990", "ID-", "."),
            ("12 mars 1990", "Date : ", "-0001"),
            ("12 mars 1990", "Date : ", " ,42"),
            ("12 mars\n1990", "Date : ", "."),
            ("001", "Âge : ", "."),
            ("7 ans", "L'article ", "."),
            ("130 ans", "Le matricule est âgé de ", "."),
            ("16:30", "Le code est ", "."),
            ("24:01", "Audience à ", "."),
            ("14 h 60", "Audience à ", "."),
            ("4 mois", "Durée : ", " / 282-99"),
        ] {
            assert_eq!(classify(f, l, r), None, "{f:?}");
        }
    }
}
