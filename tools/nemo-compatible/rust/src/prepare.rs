//! Entities-only preprocessing for the pinned GLiNER2 2.1 / NeMo profile.
use regex::Regex;
use serde::Serialize;
use std::collections::BTreeMap;
use std::sync::LazyLock;
use tokenizers::{AddedToken, Tokenizer};

pub type Error = Box<dyn std::error::Error + Send + Sync>;
pub type Result<T> = std::result::Result<T, Error>;

const SPECIAL: &[&str] = &[
    "[SEP_STRUCT]",
    "[SEP_TEXT]",
    "[P]",
    "[C]",
    "[E]",
    "[R]",
    "[L]",
    "[EXAMPLE]",
    "[OUTPUT]",
    "[DESCRIPTION]",
];

static WORDS: LazyLock<Regex> = LazyLock::new(|| {
    // Match Python's categories and branch ordering. Python re.IGNORECASE
    // adds four Unicode letters to ASCII alphabetic ranges.
    let alpha = "A-Za-zİıſK";
    let ws = r"\s\x1c-\x1f";
    let word = r"\pL\pN\pM_\u200c\u200d";
    Regex::new(&format!(
        r"(?:[hH][tT][tT][pP][sSſ]?://[^{ws}]+|[wW][wW][wW]\.[^{ws}]+)|[{alpha}0-9._%+\-]+@[{alpha}0-9.\-]+\.[{alpha}]{{2,}}|@[{alpha}0-9_]+|[{word}]+(?:[-_][{word}]+)*|[^{ws}]"
    )).expect("fixed GLiNER2 word regex")
});

#[derive(Debug, Clone, PartialEq, Eq, serde::Deserialize, Serialize)]
pub struct Window {
    pub document: usize,
    pub byte: [usize; 2],
    pub char: [usize; 2],
}

pub fn windows(docs: &[String]) -> Vec<Window> {
    windows_with_width(docs, 128)
}

pub fn windows_with_width(docs: &[String], width: usize) -> Vec<Window> {
    let width = width.clamp(4, 128);
    let stride = width * 3 / 4;
    let mut result = Vec::new();
    for (document, text) in docs.iter().enumerate() {
        let words: Vec<_> = WORDS.find_iter(text).collect();
        let byte_to_char = offsets(text);
        for first in (0..words.len()).step_by(stride) {
            let last = (first + width).min(words.len());
            let start = words[first].start();
            let end = words[last - 1].end();
            result.push(Window {
                document,
                byte: [start, end],
                char: [byte_to_char[start], byte_to_char[end]],
            });
            if last == words.len() {
                break;
            }
        }
    }
    result
}

fn offsets(text: &str) -> Vec<usize> {
    let mut result = vec![usize::MAX; text.len() + 1];
    for (i, (byte, _)) in text.char_indices().enumerate() {
        result[byte] = i;
        result[text.len()] = i + 1;
    }
    result
}

pub fn labels(requested: &[String]) -> Vec<(String, Vec<String>)> {
    let mut grouped: Vec<(String, Vec<String>)> = Vec::new();
    for label in requested {
        let model = match label.as_str() {
            "user_name" => "username",
            "state" => "state_or_region",
            "postcode" => "postal_code",
            "bank_routing_number" => "routing_number",
            "credit_debit_card" => "payment_card",
            value => value,
        };
        if let Some((_, outputs)) = grouped.iter_mut().find(|(name, _)| name == model) {
            if !outputs.contains(label) {
                outputs.push(label.clone());
            }
        } else {
            grouped.push((model.to_owned(), vec![label.clone()]));
        }
    }
    grouped
}

#[derive(Debug)]
pub struct Row {
    pub(crate) ids: Vec<i64>,
    pub schema: Vec<String>,
    pub markers: Vec<usize>,
    pub text_indices: Vec<usize>,
    pub words: Vec<String>,
    pub starts: Vec<usize>,
    pub ends: Vec<usize>,
    pub byte_spans: Vec<[usize; 2]>,
    pub model_text: String,
}

pub struct Processor {
    tokenizer: Tokenizer,
    cache: BTreeMap<String, Vec<i64>>,
}

impl Processor {
    pub fn from_path(path: impl AsRef<std::path::Path>) -> Result<Self> {
        let mut tok = Tokenizer::from_file(path)?;
        if tok.get_truncation().is_some() || tok.get_padding().is_some() {
            return Err("unanticipated tokenizer padding or truncation".into());
        }
        let expected = SPECIAL
            .iter()
            .map(|name| tok.token_to_id(name))
            .collect::<Vec<_>>();
        if expected.iter().any(Option::is_none) {
            return Err("missing model special token".into());
        }
        tok.add_special_tokens(
            &SPECIAL
                .iter()
                .map(|s| AddedToken::from(*s, true))
                .collect::<Vec<_>>(),
        );
        for (name, id) in SPECIAL.iter().zip(expected) {
            if tok.token_to_id(name) != id {
                return Err("model special token moved".into());
            }
        }
        Ok(Self {
            tokenizer: tok,
            cache: BTreeMap::new(),
        })
    }

    pub fn row(&mut self, source: &str, labels: &[(String, Vec<String>)]) -> Result<Row> {
        build_row(&self.tokenizer, &mut self.cache, source, labels)
    }

    /// `row` from a shared processor. The memo lives for this row only, so
    /// threads share the tokenizer without a lock; the ids are the same.
    pub fn row_shared(&self, source: &str, labels: &[(String, Vec<String>)]) -> Result<Row> {
        build_row(&self.tokenizer, &mut BTreeMap::new(), source, labels)
    }
}

fn extend(
    tokenizer: &Tokenizer,
    cache: &mut BTreeMap<String, Vec<i64>>,
    value: &str,
    target: &mut Vec<i64>,
) -> Result<()> {
    if let Some(ids) = cache.get(value) {
        target.extend(ids);
    } else {
        let ids = tokenizer
            .encode(value, false)?
            .get_ids()
            .iter()
            .map(|&id| i64::from(id))
            .collect::<Vec<_>>();
        target.extend(&ids);
        if cache.len() < 8192 {
            cache.insert(value.to_owned(), ids);
        }
    }
    Ok(())
}

fn build_row(
    tokenizer: &Tokenizer,
    cache: &mut BTreeMap<String, Vec<i64>>,
    source: &str,
    labels: &[(String, Vec<String>)],
) -> Result<Row> {
    if labels.is_empty() {
        return Err("entities profile requires at least one label".into());
    }
    let mut schema = vec!["(".into(), "[P]".into(), "entities".into(), "(".into()];
    for (label, _) in labels {
        schema.extend(["[E]".into(), label.clone()]);
    }
    schema.extend([")".into(), ")".into()]);
    let mut ids = Vec::new();
    let mut markers = Vec::new();
    for (i, token) in schema.iter().enumerate() {
        if i == 1 || (i >= 4 && i < schema.len() - 2 && i % 2 == 0) {
            markers.push(ids.len());
        }
        extend(tokenizer, cache, token, &mut ids)?;
    }
    extend(tokenizer, cache, "[SEP_TEXT]", &mut ids)?;
    let mut row = geometry_row(source);
    let mut text_indices = Vec::new();
    for lower in &row.words {
        text_indices.push(ids.len());
        extend(tokenizer, cache, lower, &mut ids)?;
    }
    if text_indices.iter().any(|&i| i >= ids.len()) {
        return Err("word has no accessible first-subtoken representation".into());
    }
    row.ids = ids;
    row.schema = schema;
    row.markers = markers;
    row.text_indices = text_indices;
    Ok(row)
}

#[cfg(test)]
mod shared_tests {
    use super::*;

    fn shared<T: Send + Sync>() {}

    #[test]
    fn a_shared_processor_builds_the_same_rows() {
        shared::<Processor>();
        let mut vocab = serde_json::Map::new();
        for (id, token) in [
            "[UNK]", "(", ")", "entities", "person", "city", "xyzor", "signe", ".",
        ]
        .into_iter()
        .chain(SPECIAL.iter().copied())
        .enumerate()
        {
            vocab.insert(token.to_owned(), id.into());
        }
        let json = serde_json::json!({
            "version": "1.0", "truncation": null, "padding": null, "added_tokens": [],
            "normalizer": null, "pre_tokenizer": {"type": "WhitespaceSplit"},
            "post_processor": null, "decoder": null,
            "model": {"type": "WordLevel", "vocab": vocab, "unk_token": "[UNK]"}
        });
        let path = std::env::temp_dir().join(format!("tokenizer-{}.json", std::process::id()));
        std::fs::write(&path, json.to_string()).unwrap();
        let mut processor = Processor::from_path(&path).unwrap();
        std::fs::remove_file(&path).unwrap();
        let labels = labels(&["person".to_owned(), "city".to_owned()]);
        let text = "Xyzor signe. Xyzor signe";
        let first = processor.row(text, &labels).unwrap();
        let cached = processor.row(text, &labels).unwrap();
        let shared_row = processor.row_shared(text, &labels).unwrap();
        assert_eq!(first.ids, cached.ids);
        assert_eq!(first.ids, shared_row.ids);
        assert_eq!(
            (first.markers, first.text_indices),
            (shared_row.markers, shared_row.text_indices)
        );
    }
}

/// Exact source geometry independently of the tokenizer or runtime.
pub(crate) fn geometry_row(source: &str) -> Row {
    let mut model_text = source.to_owned();
    if !source.ends_with(['.', '!', '?']) {
        model_text.push('.');
    }
    let to_char = offsets(&model_text);
    let mut row = Row {
        ids: Vec::new(),
        schema: Vec::new(),
        markers: Vec::new(),
        text_indices: Vec::new(),
        words: Vec::new(),
        starts: Vec::new(),
        ends: Vec::new(),
        byte_spans: Vec::new(),
        model_text,
    };
    for word in WORDS.find_iter(&row.model_text) {
        row.words.push(word.as_str().to_lowercase());
        row.starts.push(to_char[word.start()]);
        row.ends.push(to_char[word.end()]);
        row.byte_spans.push([word.start(), word.end()]);
    }
    row
}

#[derive(Debug, Serialize)]
pub struct Batch {
    pub ids: Vec<Vec<i64>>,
    pub mask: Vec<Vec<i64>>,
    pub schema_tokens: Vec<Vec<Vec<String>>>,
    pub window_model_text: Vec<String>,
    pub text_word_indices: Vec<Vec<usize>>,
    pub text_word_mask: Vec<Vec<bool>>,
    pub schema_special_indices: Vec<Vec<Vec<usize>>>,
    pub query_marker_indices: Vec<Vec<usize>>,
    pub query_marker_mask: Vec<Vec<bool>>,
    pub text_tokens: Vec<Vec<String>>,
    pub start: Vec<Vec<usize>>,
    pub end: Vec<Vec<usize>>,
}

pub fn batch(rows: &[Row]) -> Batch {
    let ids_width = rows.iter().map(|r| r.ids.len()).max().unwrap_or(0);
    let words_width = rows.iter().map(|r| r.words.len()).max().unwrap_or(0);
    let query_width = rows.iter().map(|r| r.markers.len() - 1).max().unwrap_or(0);
    Batch {
        ids: rows.iter().map(|r| padded(&r.ids, ids_width, 0)).collect(),
        mask: rows
            .iter()
            .map(|r| padded(&vec![1; r.ids.len()], ids_width, 0))
            .collect(),
        schema_tokens: rows.iter().map(|r| vec![r.schema.clone()]).collect(),
        window_model_text: rows.iter().map(|r| r.model_text.clone()).collect(),
        text_word_indices: rows
            .iter()
            .map(|r| padded(&r.text_indices, words_width, 0))
            .collect(),
        text_word_mask: rows
            .iter()
            .map(|r| padded(&vec![true; r.words.len()], words_width, false))
            .collect(),
        schema_special_indices: rows.iter().map(|r| vec![r.markers.clone()]).collect(),
        query_marker_indices: rows
            .iter()
            .map(|r| padded(&r.markers[1..], query_width, 0))
            .collect(),
        query_marker_mask: rows
            .iter()
            .map(|r| padded(&vec![true; r.markers.len() - 1], query_width, false))
            .collect(),
        text_tokens: rows.iter().map(|r| r.words.clone()).collect(),
        start: rows.iter().map(|r| r.starts.clone()).collect(),
        end: rows.iter().map(|r| r.ends.clone()).collect(),
    }
}

fn padded<T: Clone>(slice: &[T], width: usize, pad: T) -> Vec<T> {
    let mut data = slice.to_vec();
    data.resize(width, pad);
    data
}

#[cfg(test)]
impl Row {
    pub(crate) fn fixture_for_offsets() -> Self {
        Self {
            ids: vec![],
            schema: vec![],
            markers: vec![],
            text_indices: vec![],
            words: ["éa", "m", "."].map(str::to_owned).to_vec(),
            starts: vec![0, 2, 3],
            ends: vec![2, 3, 4],
            byte_spans: vec![[0, 3], [3, 4], [4, 5]],
            model_text: "éam.".into(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn splits_unicode_and_uses_native_window_step() {
        let documents = vec![
            "".into(),
            " \u{1c}\t ".into(),
            "  🧑‍⚖️ İrène Arnaud-Dupont ".into(),
            std::iter::repeat_n("é", 225).collect::<Vec<_>>().join(" "),
        ];
        let actual = windows(&documents);
        assert_eq!(actual.len(), 4);
        assert_eq!(actual[0].byte[0], 2);
        assert_eq!(actual[0].char[0], 2);
        assert!(actual[0].byte[1] > actual[0].char[1]);
        assert_eq!(actual[1].char, [0, 255]);
        assert_eq!(actual[2].char, [192, 447]);
        assert_eq!(actual[3].char, [384, 449]);
        assert_eq!(
            WORDS
                .find_iter("O'Neil Arnaud-Dupont")
                .map(|m| m.as_str())
                .collect::<Vec<_>>(),
            ["O", "'", "Neil", "Arnaud-Dupont"]
        );
    }

    #[test]
    fn aliases_fan_out_without_reordering() {
        let names = ["state", "first_name", "state_or_region", "state"].map(str::to_owned);
        let got = labels(&names);
        assert_eq!(
            got[0],
            (
                "state_or_region".into(),
                vec!["state".into(), "state_or_region".into()]
            )
        );
        assert_eq!(got[1].0, "first_name");
    }
}
