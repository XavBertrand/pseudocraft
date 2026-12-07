//! A repeated native quantity column seeds a search for actual rectangular
//! cells, even when the document detector misses some of a multipart list.
use std::collections::{BTreeMap, BTreeSet};

use super::{
    Bounds, LocatedTable, ReadingEvidence, cell_proof, native_cells, owner, rectangles, shared,
    valid,
};
use crate::ocr_preview::{
    frame::Frame,
    structure::PageStructure,
    table_review::{Hint, Text},
};

fn mid(r: Bounds) -> f32 {
    (r[1] + r[3]) * 0.5
}
fn right_value(s: &str) -> bool {
    let s = s.trim();
    (1..=4).contains(&s.len()) && s.bytes().all(|c| c.is_ascii_digit())
}
fn pairing(parts: &[Text]) -> Vec<(usize, usize)> {
    let mut matched = Vec::new();
    for (q, n) in parts.iter().enumerate() {
        if n.bounds[0] < 0.55 || !right_value(&n.text) {
            continue;
        }
        let mut candidates = parts.iter().enumerate().filter(|(_, l)| {
            n.bounds[0] - l.bounds[2] >= 0.018
                && l.bounds[0] < 0.55
                && l.text.chars().any(char::is_alphabetic)
                && shared(
                    [0., l.bounds[1], 1., l.bounds[3]],
                    [0., n.bounds[1], 1., n.bounds[3]],
                ) >= 0.6 * (l.bounds[3] - l.bounds[1]).min(n.bounds[3] - n.bounds[1])
        });
        if let Some((i, _)) = candidates.next()
            && candidates.next().is_none()
        {
            matched.push((i, q));
        }
    }
    // Require one strongly repeated right edge and common left column.
    // Neighbouring groups with distinct alignments are not silently merged.
    let mut best = Vec::new();
    for (i, q) in &matched {
        let a = parts[*i].bounds[0];
        let b = parts[*q].bounds[2];
        let group = matched
            .iter()
            .copied()
            .filter(|(l, r)| {
                (parts[*l].bounds[0] - a).abs() <= 0.035 && (parts[*r].bounds[2] - b).abs() <= 0.009
            })
            .collect::<Vec<_>>();
        if group.len() > best.len() {
            best = group;
        }
    }
    let mut seen = BTreeSet::new();
    if best.len() < 6 || best.iter().any(|(l, _)| !seen.insert(*l)) {
        return Vec::new();
    }
    best.sort_by(|(_, a), (_, b)| mid(parts[*a].bounds).total_cmp(&mid(parts[*b].bounds)));
    best
}

pub(in super::super) fn analyze(
    frame: &Frame,
    page: &mut PageStructure,
    reading: &ReadingEvidence<'_>,
) -> (Vec<Hint>, Vec<LocatedTable>, usize, usize) {
    let nothing = || (Vec::new(), Vec::new(), 0, 0);
    if !reading.allow_reflow
        || reading.known_images.is_none()
        || reading.positioned.len() > 512
        || reading.positioned.iter().any(|n| !valid(n.bounds))
    {
        return nothing();
    }
    let pairs = pairing(reading.positioned);
    let Some((_, first)) = pairs.first() else {
        return nothing();
    };
    let last = pairs.last().unwrap().1;
    let [w, h] = frame.dimensions();
    let region = crate::ocr_preview::RasterRegion {
        left: 0,
        top: ((reading.positioned[*first].bounds[1] - 0.075).max(0.) * h as f32).floor() as u32,
        right: w,
        bottom: ((reading.positioned[last].bounds[3] + 0.08).min(1.) * h as f32).ceil() as u32,
    };
    let Some(raster) = frame.crop(region) else {
        return nothing();
    };
    let Some(components) =
        rectangles::candidates(raster.pixels(), raster.dimensions(), [0., 0., 1., 1.])
    else {
        return nothing();
    };
    let n = region.normalized(w, h);
    let mut candidates = components
        .into_iter()
        .filter_map(|rec| {
            let mut t = rec.table;
            if t.cols != 2 || !rec.absent.is_empty() {
                return None;
            }
            t.bounds = super::affine(t.bounds, n);
            for c in &mut t.cells {
                c.bounds = super::affine(c.bounds, n);
            }
            t.cells.sort_by_key(|c| (c.row, c.col));
            let supporting = pairs
                .iter()
                .filter(|(l, r)| {
                    let owners = [l, r].map(|i| owner(&t, reading.positioned[*i].bounds));
                    let [Some(a), Some(b)] = owners else {
                        return false;
                    };
                    t.cells[a].row == t.cells[b].row
                        && t.cells[a].col == 0
                        && t.cells[b].col == 1
                        && t.cells[a].rs == 1
                        && t.cells[b].rs == 1
                })
                .count();
            (supporting > 0).then_some((supporting, t))
        })
        .collect::<Vec<_>>();
    candidates.sort_by_key(|candidate| std::cmp::Reverse(candidate.0));
    let Some((count, strong)) = candidates.first() else {
        return nothing();
    };
    if *count < 4 {
        return nothing();
    }
    let [edge_l, _, edge_r, _] = strong.bounds;
    let reading = ReadingEvidence {
        allow_verified_empty_rows: true,
        ..*reading
    };
    let mut edits = cell_proof::Splits::new();
    let mut next = page.lines.len();
    let mut verified = Vec::<LocatedTable>::new();
    let mut quantity_count = 0usize;
    let mut hints = Vec::new();
    for (count, mut table) in candidates {
        if (table.bounds[0] - edge_l).abs() > 0.012
            || (table.bounds[2] - edge_r).abs() > 0.012
            || verified.iter().any(|t| shared(t.bounds, table.bounds) > 0.)
        {
            continue;
        }
        let mut trial = next;
        let Some(patch) = native_cells::project(
            &mut table,
            &page.lines,
            &reading,
            &[],
            frame.pixels(),
            [w, h],
            &mut trial,
        ) else {
            continue;
        };
        if patch.keys().any(|key| edits.contains_key(key)) {
            continue;
        }
        let approved = patch
            .values()
            .flatten()
            .map(|(i, l)| (*i, l.text.as_str()))
            .collect::<BTreeMap<_, _>>();
        let mut cells = vec![Vec::new(); table.rows];
        let mut spans = vec![Vec::new(); table.rows];
        for c in &table.cells {
            let text = c
                .lines
                .iter()
                .filter_map(|id| approved.get(id).copied())
                .collect::<Vec<_>>();
            cells[c.row].push((!text.is_empty()).then(|| text.join("\n")));
            spans[c.row].push([c.rs, c.cs]);
        }
        hints.push(Hint {
            method: "tatrVerified",
            rows: Vec::new(),
            cells,
            spans,
        });
        edits.extend(patch);
        next = trial;
        quantity_count += count;
        verified.push(table);
    }
    if quantity_count == 0 {
        return nothing();
    }
    cell_proof::apply(page, edits, &mut verified);
    if !page
        .notices
        .contains(&crate::ocr_preview::structure::Notice::ConflictingSources)
    {
        page.notices
            .push(crate::ocr_preview::structure::Notice::ConflictingSources);
    }
    (hints, verified, quantity_count, pairs.len())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn pairs_only_uniquely_aligned_right_column() {
        let grid = |ambiguous| {
            let mut lines = Vec::new();
            for row in 0..8 {
                let t = 0.1 + row as f32 * 0.055;
                lines.push(Text {
                    text: "Fourniture".into(),
                    bounds: [0.12, t, 0.42, t + 0.02],
                });
                lines.push(Text {
                    text: (row + 1).to_string(),
                    bounds: [0.82, t, 0.84, t + 0.02],
                });
                if ambiguous && row == 0 {
                    lines.push(Text {
                        text: "Autre".into(),
                        bounds: [0.11, t, 0.44, t + 0.02],
                    });
                }
            }
            lines
        };
        assert_eq!(pairing(&grid(false)).len(), 8);
        assert_eq!(pairing(&grid(true)).len(), 7);
        let mut lines = grid(false);
        lines
            .iter_mut()
            .filter(|l| right_value(&l.text))
            .for_each(|l| {
                l.bounds[1] += 0.026;
                l.bounds[3] += 0.026;
            });
        assert!(pairing(&lines).is_empty());
    }

    #[test]
    fn native_quantities_restore_the_right_column_when_full_page_ocr_misses_it() {
        use crate::ocr_preview::structure::{self, PageKind, Source, SourceLine};
        let [w, h] = [440usize, 500];
        let mut pixels = vec![255; w * h];
        for y in 40..=440 {
            for x in [24, 308, 421] {
                pixels[y * w + x] = 0;
            }
        }
        for y in (40..=440).step_by(50) {
            for x in 24..=421 {
                pixels[y * w + x] = 0;
            }
        }
        let norm = |r: [usize; 4]| {
            [
                r[0] as f32 / w as f32,
                r[1] as f32 / h as f32,
                r[2] as f32 / w as f32,
                r[3] as f32 / h as f32,
            ]
        };
        let mut native = Vec::new();
        let mut ocr = vec![SourceLine {
            text: "Titre hors tableau".into(),
            bounds: norm([48, 6, 150, 22]),
            source: Source::Ocr,
        }];
        for row in 0..8 {
            let y = 40 + 50 * row + 14;
            for x in [65, 365] {
                pixels[y * w + x..y * w + x + 6].fill(0);
            }
            let a = norm([50, y - 4, 164, y + 12]);
            let q = norm([360, y - 4, 379, y + 12]);
            native.push(Text {
                text: format!("Article {}", row + 1),
                bounds: a,
            });
            native.push(Text {
                text: (row + 11).to_string(),
                bounds: q,
            });
            ocr.push(SourceLine {
                text: "Art-cle sans quantité".into(),
                bounds: a,
                source: Source::Ocr,
            });
        }
        let mut page = structure::analyze(ocr, PageKind::Unknown);
        let mut ppm = format!("P5\n{w} {h}\n255\n").into_bytes();
        ppm.extend(pixels);
        let frame = Frame::read(ppm.as_slice()).unwrap();
        let (hints, tables, found, expected) = analyze(
            &frame,
            &mut page,
            &ReadingEvidence {
                positioned: &native,
                known_images: Some(&[]),
                allow_reflow: true,
                allow_verified_empty_rows: false,
            },
        );
        assert_eq!((found, expected), (8, 8));
        assert_eq!(tables.len(), 1);
        assert!(page.text.starts_with("Titre hors tableau\n"));
        assert!(!page.text.contains("Art-cle"));
        for (i, row) in hints[0].cells.iter().enumerate() {
            assert_eq!(
                row[0].as_deref(),
                Some(format!("Article {}", i + 1).as_str())
            );
            assert_eq!(row[1].as_deref(), Some((i + 11).to_string().as_str()));
        }
    }

    #[cfg(feature = "pdf-compat-research")]
    #[test]
    #[ignore = "requires local raster and extracted geometry; prints only structure counts"]
    fn research_quantity_counts() {
        use crate::ocr_preview::{
            recognizer::Reader,
            structure::{self, PageKind, Source, SourceLine},
        };
        use std::{fs::File, io::BufReader, path::PathBuf};
        let env = |name| PathBuf::from(std::env::var_os(name).unwrap());
        #[derive(serde::Deserialize)]
        struct Native {
            text: String,
            bounds: Bounds,
        }
        let raw: Vec<Native> =
            serde_json::from_slice(&std::fs::read(env("PSEUDOCRAFT_Q_TEXT")).unwrap()).unwrap();
        let images: Vec<Bounds> =
            serde_json::from_slice(&std::fs::read(env("PSEUDOCRAFT_Q_IMAGES")).unwrap()).unwrap();
        let text = raw
            .into_iter()
            .map(|n| Text {
                text: n.text,
                bounds: n.bounds,
            })
            .collect::<Vec<_>>();
        let frame = Frame::read(BufReader::new(
            File::open(env("PSEUDOCRAFT_Q_FRAME")).unwrap(),
        ))
        .unwrap();
        let mut page = if std::env::var_os("PSEUDOCRAFT_Q_WITH_OCR").is_some() {
            let mut reader =
                Reader::load(&env("PSEUDOCRAFT_Q_MODELS"), &env("PSEUDOCRAFT_Q_ORT")).unwrap();
            reader
                .recognize_worker_frame(frame.clone(), None)
                .unwrap()
                .structure
        } else {
            structure::analyze(
                text.iter()
                    .map(|n| SourceLine {
                        text: n.text.clone(),
                        bounds: n.bounds,
                        source: Source::Native,
                    })
                    .collect(),
                PageKind::Native,
            )
        };
        let observed = pairing(&text).len();
        let (_, grids, quantities, _) = analyze(
            &frame,
            &mut page,
            &ReadingEvidence {
                positioned: &text,
                known_images: Some(&images),
                allow_reflow: true,
                allow_verified_empty_rows: false,
            },
        );
        println!(
            "paired={observed}, published_geometry_quantities={quantities}, grids={}",
            grids.len()
        );
        let lines = page
            .lines
            .iter()
            .map(|l| crate::ocr_preview::Line {
                text: l.text.clone(),
                bounds: l.bounds,
                pdf_bounds: None,
            })
            .collect::<Vec<_>>();
        let source = lines
            .iter()
            .map(|l| {
                if l.text.trim().is_empty() {
                    "[PASSAGE ILLISIBLE NON TRANSCRIT]"
                } else {
                    l.text.as_str()
                }
            })
            .collect::<Vec<_>>()
            .join("\n");
        let preview = crate::ocr_preview::Page {
            page: 0,
            page_count: 1,
            page_kind: crate::pdf::OcrPageKind::Indeterminate,
            image: String::new(),
            lines,
            coverage: crate::ocr_preview::Coverage::NeedsReview,
            notices: Vec::new(),
            orientation: crate::ocr_preview::orientation::Decision::unavailable(),
            structure: page,
            table_hints: Vec::new(),
            table_review: Default::default(),
            pdf_crop: [0.; 4],
            pdf_rotation: 0,
            #[cfg(windows)]
            tatr: None,
            evidence: crate::ocr_preview::PageEvidence {
                display_points: Some(frame.dimensions().map(|pixels| pixels as f32 * 72. / 200.)),
                tatr_tables: grids,
                ..Default::default()
            },
        };
        let generated =
            crate::document_geometry::GeneratedPage::from_preview(source.clone(), &preview);
        let document = crate::document_geometry::Document::new(
            &source,
            vec![generated.page],
            generated.elements,
        )
        .unwrap_or_else(|_| panic!("invalid source projection"));
        let (tables, rows) =
            crate::storage::exports::markdown_shape_for_research(&document, &source);
        println!("markdown_shape: tables={tables}, rows={rows}");
    }
}
