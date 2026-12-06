//! Optional CPU-only Table Transformer geometry. The two ONNX assets are
//! local, digest-pinned and shared with the existing ONNX Runtime. They
//! never see text, select a cell's contents, or decide publication.
#![cfg_attr(not(windows), allow(dead_code))]

use std::path::Path;

use ort::{session::Session, value::Tensor};

use super::recognizer::asset;

const FOLDER: &str = "table-transformer";
const DETECTOR_SHA256: &str = "08395131ef2c46f137d1ae4669038b27a6d69861b474052c2039c07bd307bb99";
const STRUCTURE_SHA256: &str = "d6c7ee9bb7d6044e7fae59fdb5c5b29bfed83c1f0c38060ae47bd8819a300353";
const MAX_ASSET: u64 = 128 * 1024 * 1024;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Class {
    Table,
    RotatedTable,
    Column,
    Row,
    Header,
    ProjectedHeader,
    SpanningCell,
}

#[derive(Clone, Copy, Debug)]
pub(super) struct Box {
    pub class: Class,
    pub score: f32,
    /// left/top/right/bottom normalized to the exact input image, not its
    /// enclosing page. The caller maps crop coordinates back to the page.
    pub bounds: [f32; 4],
}

struct Graph {
    session: Session,
    side: u32,
    queries: usize,
    labels: &'static [Class],
}

pub(super) struct Models {
    detector: Graph,
    structure: Graph,
}

impl Models {
    /// Caller already initialized the application's pinned ONNX runtime.
    pub(super) fn load(model_cache: &Path) -> Option<Self> {
        use Class::*;
        let folder = model_cache.join(FOLDER);
        Some(Self {
            detector: Graph::load(
                &folder.join("detector.onnx"),
                DETECTOR_SHA256,
                800,
                15,
                &[Table, RotatedTable],
            )?,
            structure: Graph::load(
                &folder.join("structure.onnx"),
                STRUCTURE_SHA256,
                1200,
                125,
                &[Table, Column, Row, Header, ProjectedHeader, SpanningCell],
            )?,
        })
    }

    pub(super) fn detect(&mut self, gray: &[u8], dims: [u32; 2]) -> Option<Vec<Box>> {
        self.detector.run(gray, dims)
    }

    pub(super) fn structure(&mut self, gray: &[u8], dims: [u32; 2]) -> Option<Vec<Box>> {
        self.structure.run(gray, dims)
    }
}

impl Graph {
    fn load(
        path: &Path,
        digest: &str,
        side: u32,
        queries: usize,
        labels: &'static [Class],
    ) -> Option<Self> {
        let bytes = asset(path, digest, MAX_ASSET).ok()?;
        let session = Session::builder()
            .ok()?
            .with_intra_threads(2)
            .ok()?
            .with_inter_threads(1)
            .ok()?
            .commit_from_memory(&bytes)
            .ok()?;
        if session.inputs.len() != 1
            || session.inputs[0].name != "pixel_values"
            || session.outputs.len() != 2
            || !session.outputs.iter().any(|o| o.name == "logits")
            || !session.outputs.iter().any(|o| o.name == "pred_boxes")
        {
            return None;
        }
        Some(Self {
            session,
            side,
            queries,
            labels,
        })
    }

    fn run(&mut self, gray: &[u8], [w, h]: [u32; 2]) -> Option<Vec<Box>> {
        let n = w.checked_mul(h)?;
        if w < 32 || h < 32 || n > super::MAX_RASTER_AREA || n as usize != gray.len() {
            return None;
        }
        let source = image::GrayImage::from_raw(w, h, gray.to_vec())?;
        let scale = self.side as f64 / w.max(h) as f64;
        let rw = (f64::from(w) * scale).round_ties_even() as u32;
        let rh = (f64::from(h) * scale).round_ties_even() as u32;
        if rw < 32 || rh < 32 {
            return None;
        }
        let fitted =
            image::imageops::resize(&source, rw, rh, image::imageops::FilterType::Triangle);
        let plane = fitted.as_raw();
        let data = [(0.485_f32, 0.229_f32), (0.456, 0.224), (0.406, 0.225)]
            .into_iter()
            .flat_map(|(mean, std)| {
                plane
                    .iter()
                    .map(move |&x| (f32::from(x) / 255. - mean) / std)
            })
            .collect::<Vec<_>>();
        let input = Tensor::from_array((
            [1usize, 3, rh as usize, rw as usize],
            data.into_boxed_slice(),
        ))
        .ok()?;
        let out = self.session.run(ort::inputs![input].ok()?).ok()?;
        let (logit_shape, logits) = out.get("logits")?.try_extract_raw_tensor::<f32>().ok()?;
        let (box_shape, boxes) = out
            .get("pred_boxes")?
            .try_extract_raw_tensor::<f32>()
            .ok()?;
        if logit_shape != [1, self.queries as i64, self.labels.len() as i64 + 1]
            || box_shape != [1, self.queries as i64, 4]
            || boxes.len() != 4 * self.queries
            || logits.len() != self.queries * (self.labels.len() + 1)
        {
            return None;
        }
        decode(logits, boxes, self.labels)
    }
}

fn decode(logits: &[f32], boxes: &[f32], labels: &[Class]) -> Option<Vec<Box>> {
    let count = labels.len() + 1;
    let mut result = Vec::new();
    for (scores, coordinates) in logits.chunks_exact(count).zip(boxes.chunks_exact(4)) {
        if scores.iter().any(|x| !x.is_finite())
            || coordinates.iter().any(|x| !(0. ..=1.).contains(x))
        {
            return None;
        }
        let (id, &top) = scores
            .iter()
            .enumerate()
            .max_by(|a, b| a.1.total_cmp(b.1))?;
        let Some(&class) = labels.get(id) else {
            continue;
        };
        let score = 1. / scores.iter().map(|&x| (x - top).exp()).sum::<f32>();
        if score < 0.5 {
            continue;
        }
        let [x, y, w, h] = <[f32; 4]>::try_from(coordinates).ok()?;
        let bounds = [
            (x - w / 2.).clamp(0., 1.),
            (y - h / 2.).clamp(0., 1.),
            (x + w / 2.).clamp(0., 1.),
            (y + h / 2.).clamp(0., 1.),
        ];
        if bounds[0] < bounds[2] && bounds[1] < bounds[3] {
            result.push(Box {
                class,
                score,
                bounds,
            });
        }
    }
    result.sort_by(|a, b| b.score.total_cmp(&a.score));
    Some(result)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn checks_geometry_and_background_before_selecting_proposals() {
        let labels = [Class::Table, Class::RotatedTable];
        let results = decode(
            &[5., 0., -5., 0., 0., 5.],
            &[0.5, 0.5, 0.5, 0.5, 0.5, 0.5, 0.5, 0.5],
            &labels,
        )
        .unwrap();
        assert_eq!(results.len(), 1);
        assert_eq!(results[0].class, Class::Table);
        assert_eq!(results[0].bounds, [0.25, 0.25, 0.75, 0.75]);
        assert!(decode(&[5., 0., -5.], &[0.5, f32::NAN, 1., 1.], &labels).is_none());
        assert!(decode(&[f32::INFINITY, 0., -5.], &[0.5, 0.5, 1., 1.], &labels).is_none());
    }
    #[test]
    #[ignore = "requires two verified local models and the application's pinned ONNX runtime"]
    fn pinned_models_run_dynamic_rasters() {
        let models = std::env::var_os("PSEUDOCRAFT_TATR_TEST_DIR").unwrap();
        let runtime = std::env::var_os("PSEUDOCRAFT_TATR_TEST_ORT").unwrap();
        anonym_core::inference::direct::initialize_pinned_runtime(Path::new(&runtime)).unwrap();
        let mut models = Models::load(Path::new(&models)).unwrap();
        let gray = vec![255; 600 * 900];
        assert!(models.detect(&gray, [600, 900]).is_some());
        assert!(models.structure(&gray, [900, 600]).is_some());
    }
}
