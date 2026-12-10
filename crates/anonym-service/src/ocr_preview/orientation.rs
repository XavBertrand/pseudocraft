//! Page orientation for the experimental OCR preview.
//!
//! The rotations below are counter-clockwise corrections applied to the
//! displayed raster, not changes to the PDF's /Rotate metadata. PDFCraft
//! has already applied that metadata at render time.

use anonym_core::inference::{device::InferenceRole, ort_session::ModelSession};
use ort::value::Tensor;
use serde::{Deserialize, Deserializer, Serialize, Serializer, de::Error as _};

const RESIZE_SHORT: f64 = 256.0;
const CROP: usize = 224;
const MEAN: [f32; 3] = [0.485, 0.456, 0.406];
const STD: [f32; 3] = [0.229, 0.224, 0.225];

/// Conservative preview policy, not a calibrated probability of correctness.
/// Three benchmark rotations scored above 0.92; wider qualification is needed.
const MIN_CONFIDENCE: f32 = 0.85;
const MIN_MARGIN: f32 = 0.20;
/// Do not allow arbitrary predictions on a center crop containing almost no
/// image contrast. An abstention is visible, and the original remains usable.
const MIN_CONTRAST_PIXELS: usize = 32;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Error {
    InvalidRaster,
    Engine,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(u16)]
pub enum QuarterTurn {
    #[default]
    Deg0 = 0,
    Deg90 = 90,
    Deg180 = 180,
    Deg270 = 270,
}

impl From<QuarterTurn> for u16 {
    fn from(turn: QuarterTurn) -> Self {
        turn as Self
    }
}

impl TryFrom<u16> for QuarterTurn {
    type Error = &'static str;

    fn try_from(degrees: u16) -> Result<Self, Self::Error> {
        match degrees {
            0 => Ok(Self::Deg0),
            90 => Ok(Self::Deg90),
            180 => Ok(Self::Deg180),
            270 => Ok(Self::Deg270),
            _ => Err("expected a correction of 0, 90, 180 or 270 degrees"),
        }
    }
}

impl Serialize for QuarterTurn {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_u16(*self as u16)
    }
}

impl<'de> Deserialize<'de> for QuarterTurn {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Self::try_from(u16::deserialize(deserializer)?).map_err(D::Error::custom)
    }
}

impl QuarterTurn {
    /// Apply a lossless quarter-turn in raster space. The identity keeps the
    /// allocation intact; 180° reverses it in place.
    pub fn rotate_gray(
        self,
        mut gray: Vec<u8>,
        w: u32,
        h: u32,
    ) -> Result<(Vec<u8>, u32, u32), Error> {
        checked_raster(gray.len(), w, h, 1)?;
        match self {
            Self::Deg0 => Ok((gray, w, h)),
            Self::Deg180 => {
                gray.reverse();
                Ok((gray, w, h))
            }
            Self::Deg90 | Self::Deg270 => {
                let (ww, hh) = (w as usize, h as usize);
                let mut out = vec![0; gray.len()];
                for (y, row) in gray.chunks_exact(ww).enumerate() {
                    for (x, pixel) in row.iter().enumerate() {
                        let j = match self {
                            Self::Deg90 => (ww - 1 - x) * hh + y,
                            _ => x * hh + hh - 1 - y,
                        };
                        out[j] = *pixel;
                    }
                }
                Ok((out, h, w))
            }
        }
    }

    /// Map an axis-aligned box [left, top, right, bottom] from the normalized
    /// corrected raster back to the original displayed page.
    pub fn inverse_bounds(self, [l, t, r, b]: [f32; 4]) -> [f32; 4] {
        match self {
            Self::Deg0 => [l, t, r, b],
            Self::Deg90 => [1.0 - b, l, 1.0 - t, r],
            Self::Deg180 => [1.0 - r, 1.0 - b, 1.0 - l, 1.0 - t],
            Self::Deg270 => [t, 1.0 - r, b, 1.0 - l],
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Status {
    Automatic,
    Uncertain,
    Manual,
    Unavailable,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Decision {
    pub applied: QuarterTurn,
    pub predicted: Option<QuarterTurn>,
    /// Raw model probability of the predicted class, not OCR confidence.
    pub confidence: Option<f32>,
    pub status: Status,
}

impl Decision {
    pub fn manual(applied: QuarterTurn) -> Self {
        Self {
            applied,
            predicted: None,
            confidence: None,
            status: Status::Manual,
        }
    }

    pub fn unavailable() -> Self {
        Self {
            applied: QuarterTurn::Deg0,
            predicted: None,
            confidence: None,
            status: Status::Unavailable,
        }
    }

    fn from_scores(scores: &[f32]) -> Result<Self, Error> {
        let classes = [
            QuarterTurn::Deg0,
            QuarterTurn::Deg90,
            QuarterTurn::Deg180,
            QuarterTurn::Deg270,
        ];
        if scores.len() != classes.len()
            || scores.iter().any(|score| !(0.0..=1.0).contains(score))
            || (scores.iter().sum::<f32>() - 1.0).abs() > 0.01
        {
            return Err(Error::Engine);
        }
        let mut rank = [0, 1, 2, 3];
        rank.sort_by(|&a, &b| scores[b].total_cmp(&scores[a]));
        let predicted = classes[rank[0]];
        let confidence = scores[rank[0]];
        let automatic = confidence >= MIN_CONFIDENCE && confidence - scores[rank[1]] >= MIN_MARGIN;
        Ok(Self {
            applied: if automatic {
                predicted
            } else {
                QuarterTurn::Deg0
            },
            predicted: Some(predicted),
            confidence: Some(confidence),
            status: if automatic {
                Status::Automatic
            } else {
                Status::Uncertain
            },
        })
    }

    fn no_evidence() -> Self {
        Self {
            status: Status::Uncertain,
            ..Self::unavailable()
        }
    }
}

pub struct Classifier(ModelSession);

impl Classifier {
    /// Load the pinned PP-LCNet x1.0 ONNX bytes after the caller has verified
    /// their integrity and initialized the existing process-wide ORT runtime.
    pub fn load(bytes: &[u8]) -> Result<Self, Error> {
        Self::load_verified(bytes.to_vec())
    }

    pub(super) fn load_verified(bytes: Vec<u8>) -> Result<Self, Error> {
        let session = ModelSession::from_verified_bytes(InferenceRole::Orientation, bytes)
            .map_err(|_| Error::Engine)?;
        if session.session().inputs.len() != 1 || session.session().outputs.len() != 1 {
            return Err(Error::Engine);
        }
        Ok(Self(session))
    }

    /// Classify a PDFCraft raster containing premultiplied RGBA pixels.
    pub fn classify_rgba(&mut self, rgba: &[u8], w: u32, h: u32) -> Result<Decision, Error> {
        let Some(data) = preprocess(rgba, w, h)? else {
            return Ok(Decision::no_evidence());
        };
        let tensor = Tensor::from_array(([1usize, 3, CROP, CROP], data.into_boxed_slice()))
            .map_err(|_| Error::Engine)?;
        self.0.execute(Error::Engine, |session| {
            let outputs = session
                .run([ort::session::SessionInputValue::from(tensor.view())])
                .map_err(|_| Error::Engine)?;
            let (shape, scores) = outputs[0]
                .try_extract_raw_tensor::<f32>()
                .map_err(|_| Error::Engine)?;
            if shape != [1, 4] {
                return Err(Error::Engine);
            }
            Decision::from_scores(scores)
        })
    }
}

fn checked_raster(len: usize, w: u32, h: u32, channels: usize) -> Result<(), Error> {
    if w == 0
        || h == 0
        || (w as usize)
            .checked_mul(h as usize)
            .and_then(|area| area.checked_mul(channels))
            != Some(len)
    {
        Err(Error::InvalidRaster)
    } else {
        Ok(())
    }
}

/// PR #17 "center" profile: bilinear resize with a short side of 256,
/// center crop 224x224, RGB / 255 and ImageNet mean/std. Compute just the
/// pixels in the final crop to bound working memory even on elongated pages.
fn preprocess(rgba: &[u8], w: u32, h: u32) -> Result<Option<Vec<f32>>, Error> {
    checked_raster(rgba.len(), w, h, 4)?;
    let ww = w as usize;
    let scale = RESIZE_SHORT / f64::from(w.min(h));
    let rw = (f64::from(w) * scale).round_ties_even() as usize;
    let rh = (f64::from(h) * scale).round_ties_even() as usize;
    let axis = |src: u32, resized: usize| {
        let crop_start = (resized - CROP) / 2;
        std::array::from_fn::<_, CROP, _>(|i| {
            let at = ((crop_start + i) as f64 + 0.5) * f64::from(src) / resized as f64 - 0.5;
            let at = at.clamp(0.0, f64::from(src - 1));
            let i0 = at as usize;
            (i0, (i0 + 1).min(src as usize - 1), (at - i0 as f64) as f32)
        })
    };
    let xs = axis(w, rw);
    let ys = axis(h, rh);
    let plane = CROP * CROP;
    let mut result = vec![0.0; 3 * plane];
    let mut histogram = [0usize; 16];
    let component = |x: usize, y: usize, c: usize| {
        let i = (y * ww + x) * 4;
        f32::from(rgba[i + c].saturating_add(255 - rgba[i + 3]))
    };
    for (y, &(y0, y1, wy)) in ys.iter().enumerate() {
        for (x, &(x0, x1, wx)) in xs.iter().enumerate() {
            let mut luma_sum = 0;
            for c in 0..3 {
                let top = component(x0, y0, c) * (1.0 - wx) + component(x1, y0, c) * wx;
                let bottom = component(x0, y1, c) * (1.0 - wx) + component(x1, y1, c) * wx;
                let pixel = ((1.0 - wy) * top + wy * bottom).round();
                result[c * plane + y * CROP + x] = (pixel / 255.0 - MEAN[c]) / STD[c];
                luma_sum += pixel as usize * [77, 150, 29][c];
            }
            histogram[luma_sum / 4096] += 1;
        }
    }
    let low = histogram
        .iter()
        .scan(0, |sum, n| {
            *sum += n;
            Some(*sum)
        })
        .position(|n| n >= MIN_CONTRAST_PIXELS)
        .ok_or(Error::InvalidRaster)?;
    let high_from_end = histogram
        .iter()
        .rev()
        .scan(0, |sum, n| {
            *sum += n;
            Some(*sum)
        })
        .position(|n| n >= MIN_CONTRAST_PIXELS)
        .ok_or(Error::InvalidRaster)?;
    Ok((low + 3 <= 15 - high_from_end).then_some(result))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exact_raster_mappings_with_dimension_swap() {
        let g = vec![0, 1, 2, 3, 4, 5];
        assert_eq!(
            QuarterTurn::Deg0.rotate_gray(g.clone(), 2, 3),
            Ok((g.clone(), 2, 3))
        );
        assert_eq!(
            QuarterTurn::Deg90.rotate_gray(g.clone(), 2, 3),
            Ok((vec![1, 3, 5, 0, 2, 4], 3, 2))
        );
        assert_eq!(
            QuarterTurn::Deg180.rotate_gray(g.clone(), 2, 3),
            Ok((vec![5, 4, 3, 2, 1, 0], 2, 3))
        );
        assert_eq!(
            QuarterTurn::Deg270.rotate_gray(g.clone(), 2, 3),
            Ok((vec![4, 2, 0, 5, 3, 1], 3, 2))
        );
        assert_eq!(
            QuarterTurn::Deg90.rotate_gray(g, 3, 3),
            Err(Error::InvalidRaster)
        );
    }

    #[test]
    fn inverse_bounds_return_the_original_top_right_pixel() {
        let a = [0.5, 0.0, 1.0, 0.25];
        let tests = [
            (QuarterTurn::Deg0, a),
            (QuarterTurn::Deg90, [0.0, 0.0, 0.25, 0.5]),
            (QuarterTurn::Deg180, [0.0, 0.75, 0.5, 1.0]),
            (QuarterTurn::Deg270, [0.75, 0.5, 1.0, 1.0]),
        ];
        for (turn, bound) in tests {
            assert_eq!(turn.inverse_bounds(bound), a);
        }
    }

    #[test]
    fn accepts_high_confidence_only_and_rejects_malformed_outputs() {
        let a = Decision::from_scores(&[0.01, 0.02, 0.06, 0.91]).unwrap();
        assert_eq!(a.status, Status::Automatic);
        assert_eq!(a.applied, QuarterTurn::Deg270);
        let b = Decision::from_scores(&[0.11, 0.79, 0.08, 0.02]).unwrap();
        assert_eq!(b.status, Status::Uncertain);
        assert_eq!(b.applied, QuarterTurn::Deg0);
        assert_eq!(b.predicted, Some(QuarterTurn::Deg90));
        assert_eq!(
            Decision::from_scores(&[f32::NAN, 1.0, 0.0, 0.0]),
            Err(Error::Engine)
        );
        assert_eq!(Decision::from_scores(&[0.5; 4]), Err(Error::Engine));
    }

    #[test]
    fn manual_wire_angles_and_uncertainty_are_unambiguous() {
        let d = Decision::manual(QuarterTurn::Deg180);
        assert_eq!(
            serde_json::to_value(d).unwrap(),
            serde_json::json!({
                "applied": 180, "predicted": null, "confidence": null, "status": "manual"
            })
        );
        assert_eq!(
            serde_json::from_str::<QuarterTurn>("270").unwrap(),
            QuarterTurn::Deg270
        );
        assert!(serde_json::from_str::<QuarterTurn>("45").is_err());
        assert_eq!(Decision::no_evidence().status, Status::Uncertain);
        assert_eq!(Decision::unavailable().status, Status::Unavailable);
    }

    #[test]
    fn crop_is_bounded_and_transparent_black_is_blank_white() {
        assert!(preprocess(&[0; 4], 1, 1).unwrap().is_none());
        assert!(preprocess(&[255; 4], 1, 1).unwrap().is_none());
        assert!(preprocess(&[0; 4], 0, 1).is_err());
        let img = [
            255, 255, 255, 255, 255, 255, 255, 255, 0, 0, 0, 255, 0, 0, 0, 255,
        ]
        .repeat(2);
        let data = preprocess(&img, 4, 2).unwrap().unwrap();
        assert_eq!(data.len(), 3 * CROP * CROP);
        assert_eq!(data[0], (1.0 - MEAN[0]) / STD[0]);
        assert_eq!(data[CROP - 1], -MEAN[0] / STD[0]);
    }
    /// Generate only artificial fixtures with research/ocr-benchmark/generate.py.
    /// The test uses the same integrity check and ORT init as the app and makes
    /// no network requests. Example invocation:
    /// `cargo test -p anonym-service --features ocr-preview lcnet_synthetic_smoke -- --ignored`
    #[test]
    #[ignore = "requires locally provisioned pinned model/runtime and PR17 synthetic fixtures"]
    fn lcnet_synthetic_smoke() {
        use super::super::{cache, recognizer::asset};
        use pdfcraft_render::{PageRenderer, RenderConfig, RenderRequest, RequestKind};
        use std::{path::PathBuf, sync::Arc, time::Instant};

        let path = |name| PathBuf::from(std::env::var_os(name).unwrap());
        anonym_core::inference::direct::initialize_pinned_runtime(&path("PSEUDOCRAFT_TEST_ORT"))
            .unwrap();
        let spec = cache::ORIENTATION;
        let model = asset(
            &path("PSEUDOCRAFT_TEST_OCR_MODELS").join(spec.name),
            spec.sha256,
            spec.bytes,
        )
        .unwrap();
        let started = Instant::now();
        let mut classifier = Classifier::load(&model).unwrap();
        eprintln!("LCNet session initialized in {:.1?}", started.elapsed());
        let corpus = path("PSEUDOCRAFT_TEST_ORIENTATION_CORPUS");
        for (name, expected) in [
            ("clean", QuarterTurn::Deg0),
            ("right90", QuarterTurn::Deg90),
            ("upside180", QuarterTurn::Deg180),
            ("left270", QuarterTurn::Deg270),
            ("skew4", QuarterTurn::Deg0),
            ("degraded", QuarterTurn::Deg0),
            ("ruled", QuarterTurn::Deg0),
            ("unruled", QuarterTurn::Deg0),
            ("merged", QuarterTurn::Deg0),
            ("columns", QuarterTurn::Deg0),
            ("en-columns", QuarterTurn::Deg0),
            ("mixed", QuarterTurn::Deg0),
        ] {
            let bytes = Arc::new(std::fs::read(corpus.join(format!("{name}.pdf"))).unwrap());
            let mut renderer = PageRenderer::new(
                bytes,
                RenderConfig {
                    reject_oversize: true,
                    ..Default::default()
                },
            );
            let raster = renderer.render(RenderRequest {
                page: 0,
                kind: RequestKind::Pixels,
                scale: 200.0 / 72.0,
                ..Default::default()
            });
            assert!(raster.error.is_none(), "synthetic {name}");
            let started = Instant::now();
            let decision = classifier
                .classify_rgba(&raster.rgba, raster.width, raster.height)
                .unwrap();
            eprintln!("synthetic {name}: {decision:?}, {:.1?}", started.elapsed());
            assert_eq!(decision.applied, expected, "synthetic {name}");
            if expected != QuarterTurn::Deg0 {
                assert_eq!(decision.status, Status::Automatic, "synthetic {name}");
            }
        }
    }
}
