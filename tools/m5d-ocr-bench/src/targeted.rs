//! Experimental Tesseract comparison, not a document acceptance policy.
use super::{Oracle, Result, elapsed, paddle, tess};
use serde::Serialize;
use std::{collections::BTreeMap, path::Path, time::Instant};

pub const BEST_SHA: &str = "907743d98915c91a3906dfbf6e48b97598346698fe53aaa797e1a064ffcac913";
const LABELS: [&str; 4] = ["name", "iban", "nir", "email"];

struct Gray {
    pixels: Vec<u8>,
    width: usize,
    height: usize,
}

impl Gray {
    fn pgm(&self) -> Vec<u8> {
        let mut bytes = format!("P5\n{} {}\n255\n", self.width, self.height).into_bytes();
        bytes.extend_from_slice(&self.pixels);
        bytes
    }

    fn quarter_turn(&self, turns: usize) -> Self {
        let (w, h) = (self.width, self.height);
        let (width, height) = if turns.is_multiple_of(2) {
            (w, h)
        } else {
            (h, w)
        };
        let mut pixels = vec![255; self.pixels.len()];
        for y in 0..h {
            for x in 0..w {
                let (u, v) = match turns % 4 {
                    0 => (x, y),
                    1 => (h - 1 - y, x),
                    2 => (w - 1 - x, h - 1 - y),
                    _ => (y, w - 1 - x),
                };
                pixels[v * width + u] = self.pixels[y * w + x];
            }
        }
        Self {
            pixels,
            width,
            height,
        }
    }

    fn crop(&self, r: Rect) -> Option<Self> {
        let x = r.x.saturating_sub(8);
        let y = r.y.saturating_sub(6);
        let right = r.right.saturating_add(12).min(self.width);
        let bottom = r.bottom.saturating_add(6).min(self.height);
        let width = right.checked_sub(x)?;
        let height = bottom.checked_sub(y)?;
        if width == 0 || height == 0 {
            return None;
        }
        let pixels = (y..bottom)
            .flat_map(|i| {
                self.pixels[i * self.width + x..i * self.width + right]
                    .iter()
                    .copied()
            })
            .collect();
        Some(Self {
            pixels,
            width,
            height,
        })
    }

    fn deskew_angle(&self) -> f64 {
        // Score concentration of dark pixels on horizontal lines, sampling the
        // centre to avoid edges. This is a small-angle correction, never OSD.
        let points: Vec<_> = (self.height / 20..self.height - self.height / 20)
            .step_by(3)
            .flat_map(|y| {
                (self.width / 20..self.width - self.width / 20)
                    .step_by(3)
                    .filter_map(move |x| {
                        (self.pixels[y * self.width + x] < 140).then_some((x as f64, y as f64))
                    })
            })
            .collect();
        if points.len() < 80 {
            return 0.0;
        }
        let score = |angle: f64| -> u64 {
            let slope = angle.to_radians().tan();
            let mut rows = vec![0u64; self.height + 2 * self.width / 10 + 8];
            let margin = (self.width / 10 + 4) as f64;
            for &(x, y) in &points {
                let i = ((y - slope * x + margin) / 3.0).floor() as usize;
                if let Some(bin) = rows.get_mut(i) {
                    *bin += 1;
                }
            }
            rows.iter().map(|n| n * n).sum()
        };
        let baseline = score(0.0);
        let mut best = (baseline, 0.0);
        for half_degrees in -8..=8 {
            let angle = f64::from(half_degrees) / 2.0;
            let evidence = score(angle);
            if evidence > best.0 {
                best = (evidence, angle);
            }
        }
        if best.0 >= baseline.saturating_mul(108) / 100 {
            best.1
        } else {
            0.0
        }
    }

    fn deskew(&self, degrees: f64) -> Self {
        let (s, c) = degrees.to_radians().sin_cos();
        let (cx, cy) = (self.width as f64 / 2.0, self.height as f64 / 2.0);
        let mut pixels = vec![255; self.pixels.len()];
        for (i, pixel) in pixels.iter_mut().enumerate() {
            let x = (i % self.width) as f64 - cx;
            let y = (i / self.width) as f64 - cy;
            let u = c * x - s * y + cx;
            let v = s * x + c * y + cy;
            if u < 0.0
                || v < 0.0
                || u >= self.width.saturating_sub(1) as f64
                || v >= self.height.saturating_sub(1) as f64
            {
                continue;
            }
            let a = u as usize;
            let b = v as usize;
            let sample = |x: usize, y: usize| f64::from(self.pixels[y * self.width + x]);
            let tx = u.fract();
            let ty = v.fract();
            *pixel = ((sample(a, b) * (1.0 - tx) + sample(a + 1, b) * tx) * (1.0 - ty)
                + (sample(a, b + 1) * (1.0 - tx) + sample(a + 1, b + 1) * tx) * ty)
                .round() as u8;
        }
        Self {
            pixels,
            width: self.width,
            height: self.height,
        }
    }
}

#[derive(Clone, Copy)]
struct Rect {
    x: usize,
    y: usize,
    right: usize,
    bottom: usize,
}
impl Rect {
    fn join(self, other: Self) -> Self {
        Self {
            x: self.x.min(other.x),
            y: self.y.min(other.y),
            right: self.right.max(other.right),
            bottom: self.bottom.max(other.bottom),
        }
    }
}
struct Word {
    text: String,
    rect: Rect,
    confidence: f64,
}
type Line = Vec<Word>;

fn lines(tsv: &str, image: &Gray) -> Result<Vec<Line>> {
    let mut groups = BTreeMap::<[usize; 4], Line>::new();
    if !tsv
        .lines()
        .next()
        .is_some_and(|s| s.starts_with("level\tpage_num\t"))
    {
        return Err("invalid OCR TSV header".into());
    }
    for line in tsv.lines().skip(1) {
        let fields: Vec<_> = line.splitn(12, '\t').collect();
        if fields.first() != Some(&"5") {
            continue;
        }
        if fields.len() != 12 {
            return Err("invalid OCR word row".into());
        }
        let n = |i: usize| fields[i].parse::<usize>();
        let x = n(6)?;
        let y = n(7)?;
        let right = x.checked_add(n(8)?).ok_or("OCR word overflow")?;
        let bottom = y.checked_add(n(9)?).ok_or("OCR word overflow")?;
        let confidence: f64 = fields[10].parse()?;
        let text = fields[11].trim();
        if text.is_empty()
            || x >= right
            || y >= bottom
            || right > image.width
            || bottom > image.height
            || !(0.0..=100.0).contains(&confidence)
        {
            continue;
        }
        groups
            .entry([n(1)?, n(2)?, n(3)?, n(4)?])
            .or_default()
            .push(Word {
                text: text.to_owned(),
                rect: Rect {
                    x,
                    y,
                    right,
                    bottom,
                },
                confidence,
            });
    }
    Ok(groups.into_values().collect())
}

fn key(label: &str) -> Option<&'static str> {
    match label.to_lowercase().trim_end_matches(':') {
        "bénéficiaire" | "beneficiaire" => Some("name"),
        "iban" => Some("iban"),
        "nir" => Some("nir"),
        "courriel" => Some("email"),
        _ => None,
    }
}

fn labeled(line: &[Word]) -> Option<(&'static str, &[Word])> {
    let first = line.first()?.text.as_str();
    let name = key(first)?;
    if first.ends_with(':') {
        return Some((name, &line[1..]));
    }
    if line.get(1).is_some_and(|w| w.text == ":") {
        return Some((name, &line[2..]));
    }
    // A missing colon can be an OCR segmentation error. Only claim this
    // narrow set of exact leading labels, never a fuzzy resemblance.
    Some((name, &line[1..]))
}

fn horizontal_forward(line: &[Word]) -> bool {
    // Tesseract can read some sideways blocks by itself. Confidence and text
    // can then tie between rasters, but TSV boxes are in input coordinates.
    // Count left-to-right neighbours to establish a visually upright line.
    let center = |w: &Word| {
        (
            (w.rect.x + w.rect.right) as i64,
            (w.rect.y + w.rect.bottom) as i64,
        )
    };
    let forward = line
        .windows(2)
        .filter(|pair| {
            let ((x0, y0), (x1, y1)) = (center(&pair[0]), center(&pair[1]));
            let dx = x1 - x0;
            dx > 0 && dx > 2 * (y1 - y0).abs()
        })
        .count();
    line.len() >= 2 && 2 * forward > line.len() - 1
}

fn evidence(lines: &[Line]) -> (usize, u64) {
    let labels = lines
        .iter()
        .filter(|line| horizontal_forward(line))
        .filter_map(|line| labeled(line).map(|(name, _)| name))
        .collect::<std::collections::BTreeSet<_>>()
        .len();
    let mut words = lines
        .iter()
        .filter(|line| horizontal_forward(line))
        .flatten()
        .map(|w| w.confidence.round() as u64)
        .collect::<Vec<_>>();
    words.sort_unstable();
    (
        labels,
        words.get(words.len() / 2).copied().unwrap_or_default(),
    )
}

fn confident(best: (usize, u64), runner_up: (usize, u64)) -> bool {
    best.0 >= 2 && (best.0 > runner_up.0 || best.1 >= runner_up.1 + 12)
}

fn read_lines(exe: &Path, assets: &Path, image: &Gray) -> Result<Vec<Line>> {
    lines(&tess(exe, assets, &image.pgm(), "3", true)?, image)
}

fn comparison_key(name: &str, value: &str) -> String {
    let words = value.split_whitespace();
    if matches!(name, "iban" | "nir") {
        words.collect()
    } else {
        words.collect::<Vec<_>>().join(" ")
    }
}

#[derive(Debug, Serialize)]
pub struct Evaluation {
    orientation: &'static str,
    clockwise_rotation_degrees: Option<usize>,
    deskew_degrees: f64,
    orientation_candidates: Vec<(usize, usize, u64)>,
    fields: BTreeMap<String, Field>,
    elapsed_ms: f64,
}

#[derive(Debug, Serialize)]
struct Field {
    status: &'static str,
    page_fast_exact: bool,
    crop_fast_exact: bool,
    crop_best_exact: bool,
    agreed_exact: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    paddle: Option<PaddleField>,
}

#[derive(Debug, Serialize)]
struct PaddleField {
    exact: bool,
    disagrees_with_tesseract_agreement: bool,
    rescues_wrong_tesseract_agreement: bool,
    compute_ms: f64,
    round_trip_ms: f64,
}

impl Field {
    fn unresolved(status: &'static str) -> Self {
        Self {
            status,
            page_fast_exact: false,
            crop_fast_exact: false,
            crop_best_exact: false,
            agreed_exact: false,
            paddle: None,
        }
    }
}

pub fn evaluate(
    exe: &Path,
    engines: (&Path, &Path, Option<&mut paddle::Paddle>),
    rgba: &[u8],
    size: (u32, u32),
    native: usize,
    oracle: &Oracle,
) -> Result<Evaluation> {
    let (fast, best, mut paddle) = engines;
    let start = Instant::now();
    let original = Gray {
        pixels: rgba.as_chunks::<4>().0.iter().map(|p| p[0]).collect(),
        width: size.0 as usize,
        height: size.1 as usize,
    };
    let mut candidates = Vec::new();
    let mut observations = Vec::new();
    let mut deskew_degrees = 0.0;
    let (status, rotation, recognized, pixels) = if native > 0 {
        // Never rotate a whole raster containing real PDF text. The mixed
        // region's own orientation is explicitly outside this experiment.
        (
            "native_present_no_rotation",
            Some(0),
            read_lines(exe, fast, &original)?,
            original,
        )
    } else {
        for turns in 0..4 {
            let guess = original.quarter_turn(turns);
            let e = evidence(&read_lines(exe, fast, &guess)?);
            candidates.push((turns, e));
            observations.push((turns * 90, e.0, e.1));
        }
        candidates.sort_unstable_by_key(|&(turns, score)| (std::cmp::Reverse(score), turns));
        let (turns, score) = candidates[0];
        if !confident(score, candidates[1].1) {
            return Ok(Evaluation {
                orientation: "review_orientation",
                clockwise_rotation_degrees: None,
                deskew_degrees,
                orientation_candidates: observations,
                fields: oracle
                    .fields
                    .keys()
                    .map(|k| (k.clone(), Field::unresolved("review_orientation")))
                    .collect(),
                elapsed_ms: elapsed(start),
            });
        }
        let guess = original.quarter_turn(turns);
        deskew_degrees = guess.deskew_angle();
        let base = read_lines(exe, fast, &guess)?;
        let (chosen, recognized) = if deskew_degrees == 0.0 {
            (guess, base)
        } else {
            let corrected = guess.deskew(deskew_degrees);
            let reread = read_lines(exe, fast, &corrected)?;
            let before = evidence(&base);
            let after = evidence(&reread);
            if after.0 < before.0 || (after.0 == before.0 && after.1 + 10 < before.1) {
                deskew_degrees = 0.0;
                (guess, base)
            } else {
                (corrected, reread)
            }
        };
        ("oriented", Some(turns * 90), recognized, chosen)
    };
    let mut attempts = BTreeMap::<&str, Vec<(&[Word], Option<Rect>)>>::new();
    for line in &recognized {
        if let Some((name, value)) = labeled(line) {
            attempts
                .entry(name)
                .or_default()
                .push((value, value.iter().map(|w| w.rect).reduce(Rect::join)));
        }
    }
    // Run selection and crop independently of expected values. Oracle text
    // only scores the candidates, never selects an orientation or value.
    let mut outputs = BTreeMap::new();
    for name in LABELS {
        let Some(&[(value, Some(rect))]) = attempts.get(name).map(Vec::as_slice) else {
            continue;
        };
        let Some(crop) = pixels.crop(rect) else {
            continue;
        };
        let first = value
            .iter()
            .map(|w| w.text.as_str())
            .collect::<Vec<_>>()
            .join(" ");
        let pgm = crop.pgm();
        outputs.insert(
            name,
            (
                first,
                tess(exe, fast, &pgm, "7", false)?,
                tess(exe, best, &pgm, "7", false)?,
                paddle
                    .as_deref_mut()
                    .map(|worker| worker.recognize(crop.width, crop.height, &crop.pixels))
                    .transpose()?,
            ),
        );
    }
    let fields = oracle
        .fields
        .iter()
        .map(|(name, expected)| {
            let Some((page, fast, best, paddle)) = outputs.get(name.as_str()) else {
                return (
                    name.clone(),
                    Field::unresolved(if attempts.contains_key(name.as_str()) {
                        "review_label"
                    } else {
                        "missing_label"
                    }),
                );
            };
            let expected = comparison_key(name, expected);
            let page = comparison_key(name, page);
            let fast = comparison_key(name, fast);
            let best = comparison_key(name, best);
            let agree = !page.is_empty() && page == fast && fast == best;
            let paddle = paddle.as_ref().map(|reading| {
                let key = comparison_key(name, &reading.text);
                let exact = key == expected;
                PaddleField {
                    exact,
                    disagrees_with_tesseract_agreement: agree && key != page,
                    rescues_wrong_tesseract_agreement: agree && page != expected && exact,
                    compute_ms: reading.compute_ms,
                    round_trip_ms: reading.round_trip_ms,
                }
            });
            (
                name.clone(),
                Field {
                    status: if agree {
                        "agreement_not_validated"
                    } else {
                        "review_divergence"
                    },
                    page_fast_exact: page == expected,
                    crop_fast_exact: fast == expected,
                    crop_best_exact: best == expected,
                    agreed_exact: agree && page == expected,
                    paddle,
                },
            )
        })
        .collect();
    Ok(Evaluation {
        orientation: status,
        clockwise_rotation_degrees: rotation,
        deskew_degrees,
        orientation_candidates: observations,
        fields,
        elapsed_ms: elapsed(start),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn clockwise_turns_preserve_pixels_and_invert() {
        let image = Gray {
            width: 3,
            height: 2,
            pixels: vec![0, 1, 2, 3, 4, 5],
        };
        let turned = image.quarter_turn(1);
        assert_eq!((turned.width, turned.height), (2, 3));
        assert_eq!(turned.pixels, [3, 0, 4, 1, 5, 2]);
        assert_eq!(turned.quarter_turn(3).pixels, image.pixels);
    }
    #[test]
    fn a_tie_or_one_label_cannot_choose_an_orientation() {
        assert!(!confident((2, 61), (2, 59)));
        assert!(!confident((1, 99), (0, 0)));
        assert!(confident((3, 52), (1, 90)));
    }
    #[test]
    fn recognized_vertical_words_are_not_upright_evidence() {
        let word = |text: &str, x, y| Word {
            text: text.into(),
            confidence: 99.0,
            rect: Rect {
                x,
                y,
                right: x + 7,
                bottom: y + 6,
            },
        };
        let vertical = vec![vec![word("IBAN:", 10, 10), word("FR00", 10, 30)]];
        let upright = vec![vec![word("IBAN:", 10, 10), word("FR00", 30, 10)]];
        assert_eq!(evidence(&vertical), (0, 0));
        assert_eq!(evidence(&upright), (1, 99));
    }

    #[test]
    fn tsv_words_keep_label_and_value_bounds_separate() {
        let gray = Gray {
            pixels: vec![255; 100 * 50],
            width: 100,
            height: 50,
        };
        let tsv = concat!(
            "level\tpage_num\tblock_num\tpar_num\tline_num\tword_num\tleft\ttop\twidth\theight\tconf\ttext\n",
            "5\t1\t1\t1\t1\t1\t1\t4\t18\t8\t90\tIBAN:\n",
            "5\t1\t1\t1\t1\t2\t24\t4\t32\t8\t90\tFR00\n",
            "5\t1\t1\t1\t2\t1\t95\t4\t8\t8\t90\tNIR:\n"
        );
        let parsed = lines(tsv, &gray).unwrap();
        assert_eq!(parsed.len(), 1);
        let (key, value) = labeled(&parsed[0]).unwrap();
        assert_eq!(key, "iban");
        assert_eq!(value[0].rect.x, 24);
        assert!(lines("unrecognized", &gray).is_err());
    }
    #[test]
    fn exact_identifier_comparison_ignores_space_but_not_lookalikes() {
        assert_eq!(comparison_key("iban", "FR00 01"), "FR0001");
        assert_ne!(comparison_key("iban", "FROO 01"), "FR0001");
        assert_ne!(comparison_key("name", "Anais"), "Anaïs");
    }
}
