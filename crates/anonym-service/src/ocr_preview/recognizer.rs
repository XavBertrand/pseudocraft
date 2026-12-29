//! Pinned OCR model loading, line detection and Latin recognition.
use super::{Error, Line, MAX_RASTER_AREA, MAX_RASTER_SIDE, cache, files, orientation::Classifier};
use anonym_core::inference::{device::InferenceRole, ort_session::ModelSession};
use ort::{session::Session, value::Tensor};
use sha2::{Digest, Sha256};
use std::{
    io::{BufReader, Read},
    path::Path,
    sync::atomic::{AtomicUsize, Ordering},
    time::{Duration, Instant},
};

const MAX_WORDS: usize = 1500;
const MAX_WIDTH: usize = 2048;
const HEIGHT: usize = 48;
const MIN_WIDTH: usize = 320;
const MAX_CROP_HEIGHT: u32 = 180;
// Lines may be read on several threads; their results are taken in order.
// Keeping the ONNX batch dimension at one preserves the existing padding and
// CTC behavior and bounds the largest input tensor to roughly 1.13 MiB.
const RECOGNITION_BATCH: usize = 32;
const MAX_RASTER_LINES: usize = 360;
// Former worst-case normalized work: 180 lines, each 2,048 units wide. A
// densely typeset page can now have twice as many short lines, but cannot
// submit more total normalized input to the recognizer than before.
const MAX_TOTAL_WIDTH: usize = 180 * MAX_WIDTH;
// Sum overlaps too: repeated/overlapping crops cost real resampling work.
const MAX_TOTAL_CROP_PIXELS: usize = 6 * MAX_RASTER_AREA as usize;
const MAX_TOTAL_TEXT_BYTES: usize = 4 * 1024 * 1024;
const DETECTION_DEADLINE: Duration = Duration::from_secs(15);
const PAGE_DEADLINE: Duration = Duration::from_secs(60);

#[derive(Clone, Copy)]
struct LineCrop {
    pixels: [u32; 4],
}

impl LineCrop {
    fn new([left, top, right, bottom]: [f32; 4], w: u32, h: u32) -> Result<Self, Error> {
        if [left, top, right, bottom].iter().any(|x| !x.is_finite())
            || left >= right
            || top >= bottom
        {
            return Err(Error::Engine);
        }
        let pad = (bottom - top).mul_add(0.13, 1.0).ceil();
        let pixels = [
            (left - pad).floor().clamp(0.0, w as f32) as u32,
            (top - pad).floor().clamp(0.0, h as f32) as u32,
            (right + pad).ceil().clamp(0.0, w as f32) as u32,
            (bottom + pad).ceil().clamp(0.0, h as f32) as u32,
        ];
        let [x0, y0, x1, y1] = pixels;
        if x0 >= x1 || y0 >= y1 {
            return Err(Error::Engine);
        }
        Ok(Self { pixels })
    }

    fn dimensions(self) -> (u32, u32) {
        let [x0, y0, x1, y1] = self.pixels;
        (x1 - x0, y1 - y0)
    }
}

fn tensor_width(w: u32, h: u32) -> Option<(usize, usize)> {
    if w == 0 || h == 0 || h > MAX_CROP_HEIGHT {
        return None;
    }
    let active = (HEIGHT * w as usize).div_ceil(h as usize);
    (active <= MAX_WIDTH).then_some((active, active.max(MIN_WIDTH)))
}

fn validate_recognition_budget(crops: &[LineCrop]) -> Result<(), Error> {
    if crops.len() > MAX_RASTER_LINES {
        return Err(Error::RecognitionLimit);
    }
    let (mut width, mut pixels) = (0, 0);
    for &crop in crops {
        let (w, h) = crop.dimensions();
        if let Some((_, tensor_width)) = tensor_width(w, h) {
            width += tensor_width;
        }
        pixels += w as usize * h as usize;
        if width > MAX_TOTAL_WIDTH || pixels > MAX_TOTAL_CROP_PIXELS {
            return Err(Error::RecognitionLimit);
        }
    }
    Ok(())
}

fn enforce_deadline(start: Instant, max: Duration, error: Error) -> Result<(), Error> {
    if start.elapsed() >= max {
        Err(error)
    } else {
        Ok(())
    }
}

/// Half the processors, at most eight, as the name detector takes.
fn recognition_threads() -> usize {
    std::thread::available_parallelism().map_or(1, |n| (n.get() / 2).clamp(1, 8))
}

/// Reads the lines on several threads and returns them in their order. No line
/// starts after the deadline of the page.
fn read_together(
    crops: &[LineCrop],
    start: Instant,
    threads: usize,
    read_line: impl Fn(LineCrop) -> Result<Option<Line>, Error> + Sync,
) -> Vec<Result<Option<Line>, Error>> {
    let next = AtomicUsize::new(0);
    let worker = || {
        let mut read = Vec::new();
        loop {
            let index = next.fetch_add(1, Ordering::Relaxed);
            let Some(&crop) = crops.get(index) else {
                return read;
            };
            let line = enforce_deadline(start, PAGE_DEADLINE, Error::RecognitionLimit)
                .and_then(|()| read_line(crop));
            read.push((index, line));
        }
    };
    let mut read: Vec<_> = std::thread::scope(|scope| {
        let workers: Vec<_> = (0..threads.min(crops.len()))
            .map(|_| scope.spawn(worker))
            .collect();
        workers
            .into_iter()
            .flat_map(|w| {
                w.join()
                    .unwrap_or_else(|panic| std::panic::resume_unwind(panic))
            })
            .collect()
    });
    read.sort_by_key(|(index, _)| *index);
    read.into_iter().map(|(_, line)| line).collect()
}

fn recognize_batches(
    crops: &[LineCrop],
    start: Instant,
    mut read_line: impl FnMut(LineCrop) -> Result<Option<Line>, Error>,
) -> Result<Vec<Line>, Error> {
    // All global size checks run before the first inference. On budget or
    // execution failure never publish the prefix as a complete transcript.
    validate_recognition_budget(crops)?;
    let mut result = Vec::with_capacity(crops.len());
    let mut text_bytes = 0;
    for batch in crops.chunks(RECOGNITION_BATCH) {
        for &crop in batch {
            enforce_deadline(start, PAGE_DEADLINE, Error::RecognitionLimit)?;
            let line = read_line(crop);
            // Backends get only a bounded input, and deadline failures are
            // checked even on the final line, after returning from inference.
            enforce_deadline(start, PAGE_DEADLINE, Error::RecognitionLimit)?;
            if let Some(line) = line? {
                text_bytes += line.text.len();
                if text_bytes > MAX_TOTAL_TEXT_BYTES {
                    return Err(Error::RecognitionLimit);
                }
                result.push(line);
            }
        }
    }
    Ok(result)
}

pub struct Reader {
    detector: ocrs::OcrEngine,
    latin: ModelSession,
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
        let latin = ModelSession::from_verified_bytes(InferenceRole::Ocr, latin)
            .map_err(|_| Error::Engine)?;
        let mut alphabet = latin
            .session()
            .metadata()
            .and_then(|m| m.custom("character"))
            .map_err(|_| Error::BadAssets)?
            .ok_or(Error::BadAssets)?
            .lines()
            .map(str::to_string)
            .collect::<Vec<_>>();
        alphabet.push(" ".into());
        if alphabet.len() != 503
            || latin.session().inputs.len() != 1
            || latin.session().outputs.len() != 1
        {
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
            .and_then(|bytes| Classifier::load_verified(bytes).ok()),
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
        self.read_bounded(gray, w, h, MAX_RASTER_LINES)
    }

    #[cfg(any(windows, all(test, feature = "pdf-compat-research")))]
    pub(super) fn read_review_crop(
        &mut self,
        gray: &[u8],
        w: u32,
        h: u32,
    ) -> Result<Vec<Line>, Error> {
        // Do not increase the existing budget for downstream table and
        // native corroboration probes, which may call OCR repeatedly.
        self.read_bounded(gray, w, h, 180)
    }

    fn read_bounded(
        &mut self,
        gray: &[u8],
        w: u32,
        h: u32,
        line_limit: usize,
    ) -> Result<Vec<Line>, Error> {
        let started = Instant::now();
        if w == 0
            || h == 0
            || w > MAX_RASTER_SIDE
            || h > MAX_RASTER_SIDE
            || w.checked_mul(h).is_none_or(|a| a > MAX_RASTER_AREA)
        {
            return Err(Error::DetectionLimit);
        }
        if gray.len() != (w * h) as usize {
            return Err(Error::Engine);
        }
        let input = self
            .detector
            .prepare_input(ocrs::ImageSource::from_bytes(gray, (w, h)).map_err(|_| Error::Engine)?)
            .map_err(|_| Error::Engine)?;
        let words = self
            .detector
            .detect_words(&input)
            .map_err(|_| Error::Engine);
        enforce_deadline(started, DETECTION_DEADLINE, Error::DetectionLimit)?;
        let words = words?;
        if words.len() > MAX_WORDS {
            return Err(Error::DetectionLimit);
        }
        let lines = self.detector.find_text_lines(&input, &words);
        enforce_deadline(started, DETECTION_DEADLINE, Error::DetectionLimit)?;
        if lines.len() > line_limit {
            return Err(Error::RecognitionLimit);
        }
        let crops = lines
            .iter()
            .map(|rects| {
                let rect = rten_imageproc::bounding_rect(rects.iter()).ok_or(Error::Engine)?;
                LineCrop::new([rect.left(), rect.top(), rect.right(), rect.bottom()], w, h)
            })
            .collect::<Result<Vec<_>, _>>()?;
        drop(lines);
        drop(words);
        drop(input);

        // All global size checks run before the first inference.
        validate_recognition_budget(&crops)?;
        let alphabet = &self.alphabet;
        if let Some(session) = self.latin.shared() {
            let mut read = read_together(&crops, started, recognition_threads(), |crop| {
                read_crop(session, alphabet, gray, w, h, crop)
            })
            .into_iter();
            return recognize_batches(&crops, started, |_| {
                read.next().unwrap_or(Err(Error::Engine))
            });
        }
        let latin = &mut self.latin;
        recognize_batches(&crops, started, |crop| {
            latin.execute(Error::Engine, |session| {
                read_crop(session, alphabet, gray, w, h, crop)
            })
        })
    }
}

/// The text of one detected line. The session is only read, and runs one
/// thread for one line: lines read together give what they give one by one.
fn read_crop(
    session: &Session,
    alphabet: &[String],
    gray: &[u8],
    w: u32,
    h: u32,
    crop: LineCrop,
) -> Result<Option<Line>, Error> {
    let [x0, y0, x1, y1] = crop.pixels;
    let (cw, ch) = crop.dimensions();
    // Preserve a detected region on any read failure unless an
    // independent pixel check identifies background only.
    let text = if let Some((active, width)) = tensor_width(cw, ch) {
        let line = (y0..y1)
            .flat_map(|y| {
                let start = (y * w + x0) as usize;
                gray[start..start + cw as usize].iter().copied()
            })
            .collect::<Vec<_>>();
        let data = input_tensor(line, cw, ch, active, width).ok_or(Error::Engine)?;
        let tensor = Tensor::from_array(([1usize, 3, HEIGHT, width], data.into_boxed_slice()))
            .map_err(|_| Error::Engine)?;
        let outputs = session
            .run([ort::session::SessionInputValue::from(tensor.view())])
            .map_err(|_| Error::Engine)?;
        let (shape, scores) = outputs[0]
            .try_extract_raw_tensor::<f32>()
            .map_err(|_| Error::Engine)?;
        if shape.len() != 3 || shape[0] != 1 || shape[2] != 504 || scores.len() > 504 * MAX_WIDTH {
            return Err(Error::Engine);
        }
        decode(scores, alphabet)?
    } else {
        String::new()
    };
    // A detector box is not by itself evidence of text. Suppress
    // only empty recognitions on a light, sparsely speckled raster
    // patch. Keep all emitted characters, including punctuation.
    if cw <= 900
        && ch <= MAX_CROP_HEIGHT
        && text.trim().is_empty()
        && background_speckles(gray, w, crop.pixels)
    {
        return Ok(None);
    }
    Ok(Some(Line {
        text,
        pdf_bounds: None,
        bounds: [
            x0 as f32 / w as f32,
            y0 as f32 / h as f32,
            x1 as f32 / w as f32,
            y1 as f32 / h as f32,
        ],
    }))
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

fn input_tensor(line: Vec<u8>, w: u32, h: u32, active: usize, width: usize) -> Option<Vec<f32>> {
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
    Some(data)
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
    #[test]
    fn lines_read_together_keep_their_order_and_their_first_failure() {
        let crops: Vec<_> = (0..90)
            .map(|y| LineCrop {
                pixels: [0, y, 10, y + 1],
            })
            .collect();
        let read = |crop: LineCrop| {
            let y = crop.pixels[1];
            if y % 31 == 30 {
                Err(Error::Engine)
            } else {
                Ok((!y.is_multiple_of(7)).then(|| Line {
                    text: y.to_string(),
                    pdf_bounds: None,
                    bounds: [0.; 4],
                }))
            }
        };
        let seen = |threads| {
            read_together(&crops, Instant::now(), threads, read)
                .into_iter()
                .map(|line| line.map(|l| l.map(|l| l.text)).map_err(|_| ()))
                .collect::<Vec<_>>()
        };
        assert_eq!(seen(1), seen(8));
        assert_eq!(seen(1).len(), crops.len());
        let late = Instant::now() - PAGE_DEADLINE;
        assert!(
            read_together(&crops, late, 4, read)
                .iter()
                .all(|line| matches!(line, Err(Error::RecognitionLimit)))
        );
    }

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
    fn dense_batch_boundaries_preserve_exact_count_order_and_bounds() {
        for count in [179, 180, 181, 192, 360] {
            let crops = (0..count)
                .map(|x| LineCrop {
                    pixels: [x, x, x + 20, x + 8],
                })
                .collect::<Vec<_>>();
            let lines = recognize_batches(&crops, Instant::now(), |crop| {
                let x = crop.pixels[0];
                Ok(Some(Line {
                    text: format!("L{x}"),
                    pdf_bounds: None,
                    bounds: crop.pixels.map(|v| v as f32 / 512.0),
                }))
            })
            .unwrap();
            assert_eq!(lines.len(), count as usize);
            for (i, line) in lines.into_iter().enumerate() {
                assert_eq!(line.text, format!("L{i}"));
                assert_eq!(line.bounds, crops[i].pixels.map(|v| v as f32 / 512.0));
            }
        }
    }

    #[test]
    fn aggregate_crop_and_tensor_budgets_are_checked_before_recognition() {
        let short = LineCrop {
            pixels: [0, 0, 20, 10],
        };
        // A 1,536 × 36 crop produces exactly 2,048 units of tensor width.
        let wide = LineCrop {
            pixels: [0, 0, 1536, 36],
        };
        let large = LineCrop {
            pixels: [0, 0, 1024, 1024],
        };
        assert_eq!(validate_recognition_budget(&[wide; 180]), Ok(()));
        assert_eq!(validate_recognition_budget(&[large; 34]), Ok(()));
        for exceeds in [vec![short; 361], vec![wide; 181], vec![large; 35]] {
            let result = recognize_batches(&exceeds, Instant::now(), |_| {
                panic!("an inadmissible workload reached the recognizer")
            });
            assert!(matches!(result, Err(Error::RecognitionLimit)));
        }
    }

    #[test]
    fn no_prefix_survives_execution_issue_or_expired_deadline() {
        let crop = LineCrop {
            pixels: [0, 0, 20, 10],
        };
        let mut calls = 0;
        let result = recognize_batches(&[crop; 360], Instant::now(), |_| {
            calls += 1;
            if calls == RECOGNITION_BATCH + 1 {
                Err(Error::Engine)
            } else {
                Ok(Some(Line {
                    text: "ligne".into(),
                    pdf_bounds: None,
                    bounds: [0.0, 0.0, 1.0, 1.0],
                }))
            }
        });
        assert!(matches!(result, Err(Error::Engine)));
        assert_eq!(calls, RECOGNITION_BATCH + 1);
        let expired = Instant::now() - PAGE_DEADLINE;
        let result = recognize_batches(&[crop], expired, |_| {
            panic!("an expired workload reached the recognizer")
        });
        assert!(matches!(result, Err(Error::RecognitionLimit)));
    }

    #[test]
    fn dense_separated_tables_keep_source_geometry_and_reading_order_under_rotation() {
        use super::super::{map_ocr_lines, orientation::QuarterTurn, structure};

        for (w, h) in [(1500, 2400), (2400, 1500)] {
            let mut crops = Vec::new();
            for table in 0..2 {
                for row in 0..32 {
                    for col in 0..3 {
                        let x = w * (1 + col * 3) / 10;
                        let y = h * 5 / 100 + table * h / 2 + row * h / 90;
                        crops.push(LineCrop {
                            pixels: [x, y, x + w / 20, y + h / 250],
                        });
                    }
                }
            }
            for turn in [
                QuarterTurn::Deg0,
                QuarterTurn::Deg90,
                QuarterTurn::Deg180,
                QuarterTurn::Deg270,
            ] {
                let mut i = 0;
                let lines = recognize_batches(&crops, Instant::now(), |crop| {
                    let [x0, y0, x1, y1] = crop.pixels;
                    i += 1;
                    Ok(Some(Line {
                        text: format!("{i:04}"),
                        pdf_bounds: None,
                        bounds: [
                            x0 as f32 / w as f32,
                            y0 as f32 / h as f32,
                            x1 as f32 / w as f32,
                            y1 as f32 / h as f32,
                        ],
                    }))
                })
                .unwrap();
                let expected = lines
                    .iter()
                    .map(|line| turn.inverse_bounds(line.bounds))
                    .collect::<Vec<_>>();
                let arranged = structure::analyze_with_order_bounds(
                    map_ocr_lines(lines, turn, None).collect(),
                    structure::PageKind::Unknown,
                );
                assert_eq!(arranged.lines.len(), 192);
                // No fused synthetic table spanning both separated blocks.
                assert!(arranged.table_candidate.is_none());
                for (i, line) in arranged.lines.into_iter().enumerate() {
                    assert_eq!(line.text, format!("{:04}", i + 1));
                    assert_eq!(line.bounds, expected[i]);
                    assert_eq!(&arranged.text[line.start..line.end], line.text);
                }
            }
        }
    }

    #[test]
    fn preprocessing_keeps_aspect_ratio_and_has_a_width_cap() {
        let (active, width) = tensor_width(200, 50).unwrap();
        let data = input_tensor(vec![255; 200 * 50], 200, 50, active, width).unwrap();
        assert_eq!(width, 320);
        assert_eq!(data.len(), 3 * 48 * 320);
        assert_eq!(data[191], 1.0);
        assert_eq!(data[192], 0.0);
        assert_eq!(tensor_width(100, 1), None);
    }
}
