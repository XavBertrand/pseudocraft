use anonym_service::ocr_preview::structure::PageStructure;
use serde::Deserialize;
use serde_json::{Value, json};
use std::io::Read;
use std::path::Path;
use unicode_normalization::UnicodeNormalization;

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Provenance {
    VisualAnnotation,
    NativeVisibleProxy,
    IndependentOcrProxy,
}

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Category {
    Text,
    Accents,
    Name,
    Address,
    Date,
    Reference,
    Amount,
}
impl Category {
    fn index(self) -> usize {
        self as usize
    }
}
const LABELS: [&str; 7] = [
    "text",
    "accents",
    "name",
    "address",
    "date",
    "reference",
    "amount",
];

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Anchor {
    text: String,
    category: Category,
    bounds: Option<[f32; 4]>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Reference {
    provenance: Provenance,
    anchors: Vec<Anchor>,
    order: Vec<[usize; 2]>,
    #[serde(default)]
    invisible_spans: u32,
}

fn bounds_valid([a, b, c, d]: [f32; 4]) -> bool {
    0.0 <= a && a < c && c <= 1.0 && 0.0 <= b && b < d && d <= 1.0
}

impl Reference {
    pub fn load(path: &Path) -> Result<Self, &'static str> {
        let mut bytes = Vec::new();
        std::fs::File::open(path)
            .map_err(|_| "reference")?
            .take(128 * 1024 + 1)
            .read_to_end(&mut bytes)
            .map_err(|_| "reference")?;
        if bytes.len() > 128 * 1024 {
            return Err("reference");
        }
        let truth: Self = serde_json::from_slice(&bytes).map_err(|_| "reference")?;
        if truth.anchors.len() > 256
            || truth.order.len() > 256
            || truth.anchors.iter().any(|a| {
                a.text.trim().is_empty()
                    || a.text.len() > 384
                    || a.bounds.is_some_and(|b| !bounds_valid(b))
            })
            || truth
                .order
                .iter()
                .any(|&[a, b]| a == b || a >= truth.anchors.len() || b >= truth.anchors.len())
            || (!matches!(truth.provenance, Provenance::VisualAnnotation)
                && !truth.order.is_empty())
        {
            return Err("reference");
        }
        Ok(truth)
    }

    pub fn score(&self, page: &PageStructure) -> Value {
        let normalized_lines: Vec<_> = page
            .lines
            .iter()
            .map(|line| normalize(&line.text))
            .collect();
        let projected = normalize(&page.text);
        let mut counts = [[0_usize; 11]; 7];
        let mut placed = Vec::with_capacity(self.anchors.len());

        for a in &self.anchors {
            let category = &mut counts[a.category.index()];
            category[0] += 1;
            let target = normalize(&a.text);
            let hits = occurrences(&projected, &target);
            category[1] += usize::from(hits > 0);
            let mut matching_regions = normalized_lines
                .iter()
                .enumerate()
                .filter(|&(_, line)| occurrences(line, &target) > 0);
            let first = matching_regions.next().map(|(i, _)| i);
            let unique = first.filter(|_| matching_regions.next().is_none());
            placed.push(unique);

            if let Some(bounds) = a.bounds {
                category[2] += 1;
                let mut regions = page
                    .lines
                    .iter()
                    .zip(&normalized_lines)
                    .filter(|(line, _)| overlap_anchor(bounds, line.bounds))
                    .collect::<Vec<_>>();
                let matching = regions
                    .iter()
                    .any(|(_, text)| occurrences(text, &target) > 0);
                category[3] += usize::from(!regions.is_empty());
                category[4] += usize::from(matching);
                category[5] += usize::from(hits > 0 && !matching);
                if !matching {
                    let canonical = numeric_typography(&target, a.category);
                    let typography = canonical.as_ref().is_some_and(|target| {
                        regions.iter().any(|(_, line)| {
                            numeric_typography(line, a.category)
                                .is_some_and(|value| occurrences(&value, target) > 0)
                        })
                    });
                    if regions.is_empty() {
                        category[7] += 1;
                    } else if typography {
                        category[8] += 1;
                    } else {
                        regions.retain(|(_, text)| !text.trim().is_empty());
                        regions.sort_by(|(a, _), (b, _)| a.bounds[0].total_cmp(&b.bounds[0]));
                        // Don't join overlapping native/OCR alternatives or
                        // different rows, even if the characters form a date.
                        let adjacent = (2..=4).contains(&regions.len())
                            && regions
                                .windows(2)
                                .all(|pair| neighbors(pair[0].0.bounds, pair[1].0.bounds));
                        let recoverable = adjacent && {
                            let joined = regions
                                .iter()
                                .map(|(_, text)| text.as_str())
                                .collect::<Vec<_>>();
                            occurrences(&joined.join(" "), &target) > 0
                                || (canonical.is_some() && {
                                    let combined = joined.join("");
                                    occurrences(&combined, &target) > 0
                                })
                        };
                        category[if recoverable { 9 } else { 10 }] += 1;
                    }
                }
            }
            category[6] += usize::from(hits > 1);
        }

        let mut pairs_scored = 0;
        let mut in_order = 0;
        for &[a, b] in &self.order {
            if let (Some(a), Some(b)) = (placed[a], placed[b])
                && a != b
            {
                pairs_scored += 1;
                in_order += usize::from(a < b);
            }
        }
        let groups: serde_json::Map<String, Value> = LABELS
            .into_iter()
            .zip(counts)
            .filter(|(_, row)| row[0] > 0)
            .map(
                |(
                    label,
                    [
                        anchors,
                        anywhere,
                        localized,
                        regions,
                        exact,
                        elsewhere,
                        repeat,
                        missing_region,
                        numeric_typography,
                        split_same_line,
                        unresolved,
                    ],
                )| {
                    (
                        label.to_owned(),
                        json!({
                            "anchors": anchors,
                            "exactAnywhere": anywhere,
                            "anchored": localized,
                            "intersectingOcrRegion": regions,
                            "exactAtAnchor": exact,
                            "exactElsewhereOnly": elsewhere,
                            "repeatCandidates": repeat,
                            "unmatchedNoIntersectingRegion": missing_region,
                            "unmatchedNumericTypography": numeric_typography,
                            "unmatchedSplitSameLine": split_same_line,
                            "unmatchedUnresolved": unresolved,
                        }),
                    )
                },
            )
            .collect();
        json!({
            "provenance": match self.provenance {
                Provenance::VisualAnnotation => "visual_annotation",
                Provenance::NativeVisibleProxy => "native_visible_proxy",
                Provenance::IndependentOcrProxy => "independent_ocr_proxy",
            },
            "categories": groups,
            "invisibleSpans": self.invisible_spans,
            "referenceOrderPairs": self.order.len(),
            "locatedOrderPairs": pairs_scored,
            "orderedPairs": in_order
        })
    }
}

fn numeric_typography(text: &str, category: Category) -> Option<String> {
    let v = match category {
        Category::Date => text.replace(['.', '-'], "/"),
        Category::Amount => {
            let symbols: Vec<_> = text.chars().collect();
            let join = |c: char| c.is_ascii_digit() || matches!(c, ',' | '.' | '€' | '$');
            symbols
                .iter()
                .enumerate()
                .filter_map(|(i, &c)| {
                    let between = i > 0
                        && i + 1 < symbols.len()
                        && join(symbols[i - 1])
                        && join(symbols[i + 1]);
                    if c.is_whitespace() && between {
                        None
                    } else if c == '.' {
                        Some(',')
                    } else {
                        Some(c)
                    }
                })
                .collect()
        }
        _ => return None,
    };
    Some(v)
}

fn neighbors(a: [f32; 4], b: [f32; 4]) -> bool {
    let shared_y = a[3].min(b[3]) - a[1].max(b[1]);
    let gap = b[0] - a[2];
    let h = (a[3] - a[1]).min(b[3] - b[1]);
    shared_y >= 0.65 * h && gap >= -0.003 && gap <= (2. * h).min(0.04)
}

fn normalize(text: &str) -> String {
    text.nfc()
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

fn occurrences(text: &str, target: &str) -> usize {
    let word = |c: char| c.is_alphanumeric() || c == '_';
    text.match_indices(target)
        .filter(|(start, hit)| {
            !text[..*start].chars().next_back().is_some_and(word)
                && !text[start + hit.len()..].chars().next().is_some_and(word)
        })
        .count()
}

fn overlap_anchor([l, t, r, b]: [f32; 4], other: [f32; 4]) -> bool {
    if !bounds_valid(other) {
        return false;
    }
    let [x, y, z, w] = other;
    let horizontal = r.min(z) - l.max(x);
    let vertical = b.min(w) - t.max(y);
    horizontal >= 0.5 * (r - l).min(z - x) && vertical >= 0.5 * (b - t).min(w - y)
}

#[cfg(test)]
mod tests {
    use super::*;
    use anonym_service::ocr_preview::structure::{PageKind, Source, SourceLine, analyze};

    #[test]
    fn distinguishes_format_and_split_without_equating_wrong_digits() {
        let input = r#"{"provenance":"visual_annotation","anchors":[{"text":"11/12/2024","category":"date","bounds":[0.05,0.1,0.4,0.2]},{"text":"12,50 €","category":"amount","bounds":[0.05,0.3,0.4,0.4]},{"text":"12,50 €","category":"amount","bounds":[0.05,0.6,0.4,0.7]}],"order":[]}"#;
        let reference: Reference = serde_json::from_str(input).unwrap();
        let line = |text: &str, bounds| SourceLine {
            text: text.into(),
            bounds,
            source: Source::Ocr,
        };
        let page = analyze(
            vec![
                line("11-12-2024", [0.05, 0.1, 0.4, 0.2]),
                line("12,50", [0.05, 0.3, 0.21, 0.4]),
                line("€", [0.225, 0.3, 0.4, 0.4]),
                line("12,60 €", [0.05, 0.6, 0.4, 0.7]),
            ],
            PageKind::Scan,
        );
        let score = reference.score(&page);
        assert_eq!(score["categories"]["date"]["unmatchedNumericTypography"], 1);
        assert_eq!(score["categories"]["amount"]["unmatchedSplitSameLine"], 1);
        assert_eq!(score["categories"]["amount"]["unmatchedUnresolved"], 1);
        assert_eq!(score["categories"]["amount"]["exactAtAnchor"], 0);
    }

    #[test]
    fn splits_detection_recognition_and_displaced_exact_hit() {
        let input = r#"{"provenance":"visual_annotation","anchors":[{"text":"Élodie","category":"name","bounds":[0.1,0.1,0.4,0.2]}],"order":[]}"#;
        let reference: Reference = serde_json::from_str(input).expect("reference");
        let page = analyze(
            vec![
                SourceLine {
                    text: "Elodie".into(),
                    bounds: [0.1, 0.1, 0.4, 0.2],
                    source: Source::Ocr,
                },
                SourceLine {
                    text: "Élodie".into(),
                    bounds: [0.1, 0.5, 0.4, 0.6],
                    source: Source::Ocr,
                },
            ],
            PageKind::Scan,
        );
        let result = reference.score(&page);
        let name = &result["categories"]["name"];
        assert_eq!(name["intersectingOcrRegion"], 1);
        assert_eq!(name["exactAtAnchor"], 0);
        assert_eq!(name["exactElsewhereOnly"], 1);
        assert!(!result.to_string().contains("Élodie"));
    }
}

#[derive(Default, Deserialize)]
pub struct Synthetic {
    #[serde(default)]
    pub fields: Vec<String>,
    #[serde(default)]
    pub lines: Vec<String>,
    #[serde(default)]
    pub order: Vec<String>,
    #[serde(default)]
    pub cells: Vec<Vec<String>>,
}

impl Synthetic {
    pub fn valid(&self) -> bool {
        self.fields.len() <= 128
            && self.lines.len() <= 128
            && self.order.len() <= 128
            && self.cells.len() <= 24
            && self.cells.iter().all(|row| row.len() <= 12)
            && self
                .fields
                .iter()
                .chain(&self.lines)
                .chain(&self.order)
                .chain(self.cells.iter().flatten())
                .all(|s| s.len() <= 512 && !s.trim().is_empty())
    }

    pub fn score(&self, page: &PageStructure) -> Value {
        let text = normalize(&page.text);
        let reference = normalize(&self.lines.join(" "));
        let expected = reference.chars().collect::<Vec<_>>();
        let observed = text.chars().collect::<Vec<_>>();
        let words_expected = reference.split_whitespace().collect::<Vec<_>>();
        let words_observed = text.split_whitespace().collect::<Vec<_>>();
        let mut pairs = 0;
        let mut ordered = 0;
        let positions = self
            .order
            .iter()
            .map(|anchor| {
                let target = normalize(anchor);
                if occurrences(&text, &target) == 1 {
                    text.find(&target)
                } else {
                    None
                }
            })
            .collect::<Vec<_>>();
        for (i, start) in positions.iter().enumerate() {
            for remaining in &positions[i + 1..] {
                if let (Some(a), Some(b)) = (start, remaining)
                    && a != b
                {
                    pairs += 1;
                    ordered += usize::from(a < b);
                }
            }
        }
        let mut cells = 0;
        if let Some(table) = &page.table_candidate {
            for candidate in &table.cells {
                // All structured fixtures have one header row. Do not select
                // a row shift with knowledge of the expected outputs.
                let Some(row) = candidate.row.checked_sub(1).and_then(|i| self.cells.get(i)) else {
                    continue;
                };
                if let (Some(cell), Some(observed)) =
                    (row.get(candidate.column), page.lines.get(candidate.line))
                {
                    cells += usize::from(normalize(cell) == normalize(&observed.text));
                }
            }
        }
        let cer = (!expected.is_empty())
            .then(|| edit_distance(&expected, &observed))
            .flatten();
        let wer = (!words_expected.is_empty())
            .then(|| edit_distance(&words_expected, &words_observed))
            .flatten();
        json!({
            "characterEdits": cer,
            "referenceCharacters": expected.len(),
            "wordEdits": wer,
            "referenceWords": words_expected.len(),
            "orderPairsExact": ordered,
            "orderPairsCompared": pairs,
            "orderPairsExpected": self.order.len() * self.order.len().saturating_sub(1) / 2,
            "tableCellsExact": cells,
            "tableCellsExpected": self.cells.iter().map(Vec::len).sum::<usize>(),
        })
    }
}

fn edit_distance<T: Eq>(a: &[T], b: &[T]) -> Option<usize> {
    if a.len().checked_mul(b.len())? > 8_000_000 {
        return None;
    }
    let mut row: Vec<_> = (0..=b.len()).collect();
    for (i, x) in a.iter().enumerate() {
        let mut diagonal = row[0];
        row[0] = i + 1;
        for (j, y) in b.iter().enumerate() {
            let above = row[j + 1];
            row[j + 1] = (diagonal + usize::from(x != y))
                .min(1 + row[j])
                .min(1 + above);
            diagonal = above;
        }
    }
    row.last().copied()
}
