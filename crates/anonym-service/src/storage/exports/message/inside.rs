//! What a file name, a web address or a mail holds of the case. Nothing is
//! rewritten inside one, but a value of the case is not left there in silence.
use super::values::Values;
use super::words::fold;
use super::*;
use anonym_core::txt::nominal_dictionary::lexicon;

/// One sealed stretch which holds values of the case.
pub(super) struct Held {
    pub span: ByteSpan,
    /// A file name: the engine never replaces one, so the user is asked.
    pub file: bool,
    /// The user's answer, once given.
    pub answer: Option<bool>,
}

/// The endings which make a word a file name.
pub(super) fn extension(ending: &str) -> bool {
    const EXTENSIONS: &str = "pdf doc docx odt rtf txt md xls xlsx ods csv ppt pptx jpg jpeg png gif tif tiff \
         zip rar 7z eml msg mp3 mp4 m4a wav";
    let ending = ending.to_ascii_lowercase();
    EXTENSIONS.split_whitespace().any(|e| e == ending)
}

/// Whether the token is a mail or a web address, which the engine replaces.
pub(super) fn address(token: &str) -> bool {
    let lower = token.to_ascii_lowercase();
    lower.contains("://") || lower.starts_with("www.") || lower.contains('@')
}

/// "%20" and the like, as the characters they stand for.
fn decoded(token: &str) -> String {
    let bytes = token.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut at = 0;
    while at < bytes.len() {
        let coded = (bytes[at] == b'%')
            .then(|| token.get(at + 1..at + 3))
            .flatten()
            .and_then(|hex| u8::from_str_radix(hex, 16).ok());
        match coded {
            Some(byte) => {
                out.push(byte);
                at += 3;
            }
            None => {
                out.push(bytes[at]);
                at += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// A run of letters or of digits of a token.
struct Piece {
    /// Small letters, no accents.
    folded: String,
    lower: bool,
}

/// The token cut at every separator, change of case, and between letters and
/// digits. Neighbours are joined again to find a value.
fn pieces(token: &str) -> Vec<Piece> {
    let mut found: Vec<String> = Vec::new();
    let mut previous = ' ';
    for c in token.chars() {
        if unicode_normalization::char::is_combining_mark(c) {
            if let Some(word) = found.last_mut() {
                word.push(c);
            }
            continue;
        }
        if c.is_alphanumeric() {
            let cut = !previous.is_alphanumeric()
                || previous.is_numeric() != c.is_numeric()
                || previous.is_lowercase() && c.is_uppercase();
            if cut {
                found.push(String::new());
            }
            if let Some(word) = found.last_mut() {
                word.push(c);
            }
        }
        previous = c;
    }
    found
        .into_iter()
        .map(|word| Piece {
            lower: word.chars().next().is_some_and(char::is_lowercase),
            folded: fold(&word),
        })
        .collect()
}

/// The values of the case written in `token`. A common word in small letters
/// and a short number say nothing, as outside a file name.
pub(super) fn held(
    token: &str,
    people: &std::collections::BTreeMap<String, String>,
    values: &Values,
) -> Vec<String> {
    let token = decoded(token);
    let pieces = pieces(&token);
    let mut found = Vec::new();
    for from in 0..pieces.len() {
        let mut joined = String::new();
        for to in from..pieces.len() {
            joined.push_str(&pieces[to].folded);
            let single = from == to;
            let common = single && pieces[from].lower && {
                let word = &pieces[from].folded;
                lexicon::is_common_word(word) || lexicon::is_function_word(word)
            };
            let digits = joined.bytes().all(|b| b.is_ascii_digit());
            if joined.len() < 2 || common || digits && joined.len() <= 4 {
                continue;
            }
            let original = people
                .get(&joined)
                .map(String::as_str)
                .or_else(|| values.compact_match(&joined));
            if let Some(original) = original {
                found.push(original.to_owned());
            }
        }
    }
    for three in pieces.windows(3) {
        if let Some(original) = values.date_of(&three[0].folded, &three[1].folded, &three[2].folded)
        {
            found.push(original.to_owned());
        }
    }
    found.sort();
    found.dedup();
    found
}
