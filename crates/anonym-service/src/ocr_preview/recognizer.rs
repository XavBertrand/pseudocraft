//! Pinned OCR model loading, line detection and Latin recognition.
use super::{Error, Line, MAX_LINES, cache, files, orientation::Classifier};
use ort::{session::Session, value::Tensor};
use sha2::{Digest, Sha256};
use std::{
    io::{BufReader, Read},
    path::Path,
};

const MAX_WORDS: usize = 1500;
const MAX_WIDTH: usize = 2048;
const HEIGHT: usize = 48;

pub struct Reader {
    detector: ocrs::OcrEngine,
    latin: Session,
    alphabet: Vec<String>,
    #[cfg(windows)]
    pub(super) table_fallback: Option<super::table_review::Fallback>,
    #[cfg(windows)]
    tatr_cache: Option<std::path::PathBuf>,
    #[cfg(windows)]
    pub(super) tatr: Option<super::tatr_runtime::Models>,
    pub(super) orientation: Option<Classifier>,
}

pub(super) fn asset(path: &Path, expected: &str, max: u64) -> Result<Vec<u8>, Error> {
    files::validate_local(path, false).map_err(|error| {
        if error == files::Error::ReadFailed {
            Error::MissingAssets
        } else {
            Error::BadAssets
        }
    })?;
    let file = files::open_read(path).map_err(|_| Error::MissingAssets)?;
    if !file.metadata().is_ok_and(|m| m.is_file() && m.len() <= max) {
        return Err(Error::BadAssets);
    }
    let mut bytes = Vec::new();
    BufReader::new(file)
        .take(max + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| Error::BadAssets)?;
    if bytes.len() as u64 > max || format!("{:x}", Sha256::digest(&bytes)) != expected {
        return Err(Error::BadAssets);
    }
    Ok(bytes)
}

impl Reader {
    pub fn load(dir: &Path, runtime: &Path) -> Result<Self, Error> {
        let detection = asset(
            &dir.join(cache::DETECTOR.name),
            cache::DETECTOR.sha256,
            cache::DETECTOR.bytes,
        )?;
        let latin = asset(
            &dir.join(cache::LATIN.name),
            cache::LATIN.sha256,
            cache::LATIN.bytes,
        )?;
        anonym_core::inference::direct::initialize_pinned_runtime(runtime)
            .map_err(|_| Error::Runtime)?;
        let detective = rten::Model::load(detection).map_err(|_| Error::Engine)?;
        let detector = ocrs::OcrEngine::new(ocrs::OcrEngineParams {
            detection_model: Some(detective),
            ..Default::default()
        })
        .map_err(|_| Error::Engine)?;
        let latin = Session::builder()
            .and_then(|b| b.with_intra_threads(1))
            .and_then(|b| b.with_inter_threads(1))
            .and_then(|b| b.commit_from_memory(&latin))
            .map_err(|_| Error::Engine)?;
        let mut alphabet = latin
            .metadata()
            .and_then(|m| m.custom("character"))
            .map_err(|_| Error::BadAssets)?
            .ok_or(Error::BadAssets)?
            .lines()
            .map(str::to_string)
            .collect::<Vec<_>>();
        alphabet.push(" ".into());
        if alphabet.len() != 503 || latin.inputs.len() != 1 || latin.outputs.len() != 1 {
            return Err(Error::BadAssets);
        }
        Ok(Self {
            detector,
            latin,
            alphabet,
            #[cfg(windows)]
            table_fallback: Some(super::table_review::Fallback::new(dir)),
            #[cfg(windows)]
            tatr_cache: Some(dir.to_path_buf()),
            #[cfg(windows)]
            tatr: None,
            orientation: asset(
                &dir.join(cache::ORIENTATION.name),
                cache::ORIENTATION.sha256,
                cache::ORIENTATION.bytes,
            )
            .ok()
            .and_then(|bytes| Classifier::load(&bytes).ok()),
        })
    }

    #[cfg(windows)]
    pub(super) fn take_table_transformer(&mut self) -> Option<super::tatr_runtime::Models> {
        if let Some(dir) = self.tatr_cache.take() {
            self.tatr = super::tatr_runtime::Models::load(&dir);
        }
        self.tatr.take()
    }

    pub(super) fn read(&mut self, gray: &[u8], w: u32, h: u32) -> Result<Vec<Line>, Error> {
        let input = self
            .detector
            .prepare_input(ocrs::ImageSource::from_bytes(gray, (w, h)).map_err(|_| Error::Engine)?)
            .map_err(|_| Error::Engine)?;
        let words = self
            .detector
            .detect_words(&input)
            .map_err(|_| Error::Engine)?;
        if words.len() > MAX_WORDS {
            return Err(Error::Limit);
        }
        let lines = self.detector.find_text_lines(&input, &words);
        if lines.len() > MAX_LINES {
            return Err(Error::Limit);
        }
        let mut result = Vec::with_capacity(lines.len());
        for rects in lines {
            let Some(rect) = rten_imageproc::bounding_rect(rects.iter()) else {
                continue;
            };
            let (left, top, right, bottom) = (rect.left(), rect.top(), rect.right(), rect.bottom());
            if [left, top, right, bottom].iter().any(|x| !x.is_finite())
                || left >= right
                || top >= bottom
            {
                return Err(Error::Engine);
            }
            let pad = (bottom - top).mul_add(0.13, 1.0).ceil();
            let x0 = (left - pad).floor().clamp(0.0, w as f32) as u32;
            let y0 = (top - pad).floor().clamp(0.0, h as f32) as u32;
            let x1 = (right + pad).ceil().clamp(0.0, w as f32) as u32;
            let y1 = (bottom + pad).ceil().clamp(0.0, h as f32) as u32;
            if x0 >= x1 || y0 >= y1 {
                continue;
            }
            let (cw, ch) = (x1 - x0, y1 - y0);
            let line = (y0..y1)
                .flat_map(|y| {
                    let start = (y * w + x0) as usize;
                    gray[start..start + cw as usize].iter().copied()
                })
                .collect::<Vec<_>>();
            // Preserve a detected region on any read failure unless an
            // independent pixel check identifies background only.
            let text = if let Some(data) = input_tensor(line, cw, ch) {
                let (width, data) = data;
                let tensor =
                    Tensor::from_array(([1usize, 3, HEIGHT, width], data.into_boxed_slice()))
                        .map_err(|_| Error::Engine)?;
                let outputs = self
                    .latin
                    .run(ort::inputs![tensor].map_err(|_| Error::Engine)?)
                    .map_err(|_| Error::Engine)?;
                let (shape, scores) = outputs[0]
                    .try_extract_raw_tensor::<f32>()
                    .map_err(|_| Error::Engine)?;
                if shape.len() != 3
                    || shape[0] != 1
                    || shape[2] != 504
                    || scores.len() > 504 * MAX_WIDTH
                {
                    return Err(Error::Engine);
                }
                decode(scores, &self.alphabet)?
            } else {
                String::new()
            };
            // A detector box is not by itself evidence of text. Suppress
            // only empty recognitions on a light, sparsely speckled raster
            // patch. Keep all emitted characters, including punctuation.
            if cw <= 900
                && ch <= 180
                && text.trim().is_empty()
                && background_speckles(gray, w, [x0, y0, x1, y1])
            {
                continue;
            }
            result.push(Line {
                text,
                pdf_bounds: None,
                bounds: [
                    x0 as f32 / w as f32,
                    y0 as f32 / h as f32,
                    x1 as f32 / w as f32,
                    y1 as f32 / h as f32,
                ],
            });
        }
        Ok(result)
    }
}

// Work on the unresized crop, with a deliberately conservative definition
// of scan noise. Bounded and fail-closed: a dark dot, dense dirt, clustered
// faint ink or poorly lit background all keep the unreadable marker.
fn background_speckles(gray: &[u8], stride: u32, [l, t, r, b]: [u32; 4]) -> bool {
    let (Some(w), Some(h)) = (r.checked_sub(l), b.checked_sub(t)) else {
        return false;
    };
    let (w, h) = (w as usize, h as usize);
    let Some(area) = w.checked_mul(h) else {
        return false;
    };
    if w < 7
        || h < 7
        || area > 50_000
        || r > stride
        || (b as usize).saturating_mul(stride as usize) > gray.len()
    {
        return false;
    }
    let stride = stride as usize;
    let sample = |x: usize, y: usize| gray[(y + t as usize) * stride + x + l as usize];
    let mut hist = [0u32; 256];
    for y in 0..h {
        for x in 0..w {
            hist[sample(x, y) as usize] += 1;
        }
    }
    let mut total = area as u32 * 3 / 4;
    let mut background = None;
    for (i, &n) in hist.iter().enumerate() {
        if total < n {
            background = Some(i as u8);
            break;
        }
        total -= n;
    }
    let Some(background) = background.filter(|&b| b >= 224) else {
        return false;
    };
    let threshold = background - 8;
    let stronger = background - 30;
    if hist[..(background - 55) as usize].iter().any(|&n| n > 0)
        || (hist[..=threshold as usize].iter().sum::<u32>() as usize) * 100 > area * 4
    {
        return false;
    }
    for y in 0..h {
        for x in 0..w {
            if sample(x, y) > threshold {
                continue;
            }
            let mut neighbours = 0;
            for dy in y.saturating_sub(1)..=(y + 1).min(h - 1) {
                for dx in x.saturating_sub(1)..=(x + 1).min(w - 1) {
                    if (dx != x || dy != y) && sample(dx, dy) <= threshold {
                        neighbours += 1;
                        if neighbours >= 2
                            || (sample(x, y) <= stronger && sample(dx, dy) <= stronger)
                        {
                            return false;
                        }
                    }
                }
            }
        }
    }
    true
}

fn input_tensor(line: Vec<u8>, w: u32, h: u32) -> Option<(usize, Vec<f32>)> {
    if w == 0 || h == 0 || h > 180 {
        return None;
    }
    let active = (HEIGHT * w as usize).div_ceil(h as usize);
    if active == 0 || active > MAX_WIDTH {
        return None;
    }
    let width = active.max(320);
    let gray = image::GrayImage::from_raw(w, h, line)?;
    let gray = image::imageops::resize(
        &gray,
        active as u32,
        HEIGHT as u32,
        image::imageops::FilterType::Triangle,
    );
    let mut data = vec![0.0; 3 * HEIGHT * width];
    for ch in 0..3 {
        for y in 0..HEIGHT {
            for x in 0..active {
                data[(ch * HEIGHT + y) * width + x] =
                    f32::from(gray.as_raw()[y * active + x]) / 127.5 - 1.0;
            }
        }
    }
    Some((width, data))
}

fn decode(scores: &[f32], alphabet: &[String]) -> Result<String, Error> {
    let count = alphabet.len() + 1;
    let mut previous = 0;
    let mut text = String::new();
    for row in scores.chunks_exact(count) {
        if row.iter().any(|v| !v.is_finite()) {
            return Err(Error::Engine);
        }
        let ix = row
            .iter()
            .enumerate()
            .fold(0, |best, (i, &v)| if v > row[best] { i } else { best });
        if ix != 0 && ix != previous {
            text.push_str(&alphabet[ix - 1]);
        }
        previous = ix;
    }
    Ok(text)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn screen_out_isolated_speckles_but_keep_faint_strokes_and_dark_dots() {
        let w = 100;
        let h = 40;
        let mut p = vec![245; w * h];
        for i in [
            125, 180, 313, 602, 710, 1190, 1350, 1900, 2130, 2288, 2504, 2992,
        ] {
            p[i] = 218;
        }
        let crop = [0, 0, w as u32, h as u32];
        assert!(background_speckles(&p, w as u32, crop));
        let offset = 20 * w + 31;
        for i in 0..4 {
            p[offset + i * w] = 236;
        }
        assert!(!background_speckles(&p, w as u32, crop));
        for i in 0..4 {
            p[offset + i * w] = 245;
        }
        p[offset] = 100;
        assert!(!background_speckles(&p, w as u32, crop));
        let dark = vec![205; w * h];
        assert!(!background_speckles(&dark, w as u32, crop));
    }

    #[test]
    fn dense_mottling_and_diagonal_ink_remain_for_review() {
        let w = 100;
        let h = 40;
        let mut p = vec![245; w * h];
        for i in (0..p.len()).step_by(9) {
            p[i] = 218;
        }
        assert!(!background_speckles(
            &p,
            w as u32,
            [0, 0, w as u32, h as u32]
        ));
        p.fill(245);
        for i in 0..3 {
            p[1000 + i * (w + 1)] = 225;
        }
        assert!(!background_speckles(
            &p,
            w as u32,
            [0, 0, w as u32, h as u32]
        ));
    }

    #[test]
    fn ctc_blank_separates_repeated_letters() {
        let alphabet = vec!["A".into(), "B".into()];
        let scores = [0., 1., 0., 0., 1., 0., 1., 0., 0., 0., 1., 0., 0., 0., 1.];
        assert_eq!(decode(&scores, &alphabet), Ok("AAB".into()));
        assert_eq!(decode(&[f32::NAN, 0., 0.], &alphabet), Err(Error::Engine));
    }

    #[test]
    fn preprocessing_keeps_aspect_ratio_and_has_a_width_cap() {
        let (width, data) = input_tensor(vec![255; 200 * 50], 200, 50).unwrap();
        assert_eq!(width, 320);
        assert_eq!(data.len(), 3 * 48 * 320);
        assert_eq!(data[191], 1.0);
        assert_eq!(data[192], 0.0);
        assert!(input_tensor(vec![0; 100], 100, 1).is_none());
    }
}
