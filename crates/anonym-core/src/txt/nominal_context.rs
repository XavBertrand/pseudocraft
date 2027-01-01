//! Civil titles are source geometry and context, not identity proof.
use super::{identity::person_title_end, pseudonyms::GivenNameGender, surface::word};

#[derive(Clone, Copy)]
pub(super) struct LocalTitle {
    pub(super) span: [usize; 2],
    pub(super) name_start: usize,
    pub(super) wrapped: bool,
    pub(super) gender: Option<GivenNameGender>,
    /// Long titles and initial-like forms at the end of a line are weak clues.
    /// They cannot justify dropping a separate protection.
    pub(super) clearable: bool,
}

pub(super) fn horizontal(ch: char) -> bool {
    matches!(ch, ' ' | '\u{a0}' | '\u{202f}')
}

fn make_title(source: &str, span: [usize; 2], name_start: usize) -> Option<LocalTitle> {
    let title = source.get(span[0]..span[1])?;
    let separator = source.get(span[1]..name_start)?;
    let wrapped = matches!(separator, "\n" | "\r\n");
    if !(wrapped
        || !separator.is_empty()
            && separator.chars().count() <= 3
            && separator.chars().all(horizontal))
    {
        return None;
    }
    let probe = format!("{title} ");
    if person_title_end(&probe) != Some(probe.len()) {
        return None;
    }
    let token = title.to_ascii_lowercase();
    let gender = match token.as_str() {
        "mme" | "mme." | "madame" | "mlle" | "mlle." | "mademoiselle" => {
            Some(GivenNameGender::Feminine)
        }
        "m." | "mr" | "mr." | "monsieur" => Some(GivenNameGender::Masculine),
        _ => None,
    };
    Some(LocalTitle {
        span,
        name_start,
        wrapped,
        gender,
        clearable: !wrapped
            || matches!(
                token.as_str(),
                "mme" | "mme." | "mlle" | "mlle." | "dr" | "dr."
            ),
    })
}

pub(super) fn title_before(source: &str, name_start: usize) -> Option<LocalTitle> {
    let before = source.get(..name_start)?;
    let body = before.trim_end_matches(horizontal);
    let body = if body.len() == before.len() {
        body.strip_suffix("\r\n")
            .or_else(|| body.strip_suffix('\n'))?
    } else {
        body
    };
    let title_end = body.len();
    let title_start = body
        .char_indices()
        .rev()
        .take_while(|(_, ch)| title_char(*ch))
        .last()
        .map_or(title_end, |(i, _)| i);
    // A dotted initial, a contracted name, or a token ending in one of
    // these sequences cannot become a title via its final component.
    if title_start == title_end
        || body[..title_start]
            .chars()
            .next_back()
            .is_some_and(|c| word(c) || matches!(c, '\'' | '’' | '-' | '\u{2010}' | '\u{2011}'))
    {
        return None;
    }
    make_title(source, [title_start, title_end], name_start)
}

fn title_char(ch: char) -> bool {
    ch.is_alphabetic() || ch == '.'
}

pub(super) fn title_prefix(source: &str) -> Option<LocalTitle> {
    let title_end = source.find(|ch| !title_char(ch))?;
    let after_title = &source[title_end..];
    let name = after_title
        .strip_prefix("\r\n")
        .or_else(|| after_title.strip_prefix('\n'))
        .unwrap_or_else(|| after_title.trim_start_matches(horizontal));
    if !name.is_empty() && !name.starts_with(char::is_alphabetic) {
        return None;
    }
    make_title(source, [0, title_end], source.len() - name.len())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn title_geometry_distinguishes_wraps_from_layout_boundaries() {
        for (text, wrapped, clearable) in [
            ("Mme Martel", false, true),
            ("Mme\u{a0}Martel", false, true),
            ("Mme\u{202f}Martel", false, true),
            ("Mme\nMartel", true, true),
            ("Mme\r\nMartel", true, true),
            ("Madame\nMartel", true, false),
            ("Monsieur\nDuval", true, false),
            ("M.\nDuval", true, false),
            ("Mme\nLe Gall", true, true),
        ] {
            let from_prefix = title_prefix(text).unwrap();
            let from_name = title_before(text, from_prefix.name_start).unwrap();
            assert_eq!(from_prefix.span, from_name.span, "{text}");
            assert_eq!(from_name.wrapped, wrapped, "{text}");
            assert_eq!(from_name.clearable, clearable, "{text}");
        }
        for (text, anchor) in [
            ("Mme\n\nMartel", "Martel"),
            ("Mme\n  Martel", "Martel"),
            ("Mme    Martel", "Martel"),
            ("Mme\tMartel", "Martel"),
            ("Mme\n- Martel", "Martel"),
            ("Mme\n1. Martel", "Martel"),
            ("Madame Anne\nMartel", "Martel"),
            ("D'Mme Martel", "Martel"),
        ] {
            assert!(
                title_before(text, text.find(anchor).unwrap()).is_none(),
                "{text}"
            );
        }
    }
}
