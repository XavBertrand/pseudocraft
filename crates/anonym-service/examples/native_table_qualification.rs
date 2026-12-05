//! Reproducible, synthetic-only qualification of the native grid stage.
use anonym_service::{
    document_geometry::{
        CellContent, Document, Table,
        native_table::{Run, Stroke, reconstruct},
    },
    pdf,
};
use serde::Deserialize;
use serde_json::{Value, json};
use std::time::Instant;

#[derive(Deserialize)]
struct Case {
    id: String,
    native_coverage_proved: bool,
    strokes: Vec<[[f32; 2]; 2]>,
    runs: Vec<([f32; 4], String)>,
}

fn table_json(t: &Table) -> Value {
    json!({
        "bbox": t.bounds,
        "rows": t.rows,
        "columns": t.columns,
        "cells": t.cells.iter().map(|c| {
            let (state, runs): (_, &[usize]) = match &c.content {
                CellContent::Elements(ids) => ("elements", ids),
                CellContent::Empty => ("empty", &[]),
                CellContent::Uncertain => ("unknown", &[]),
            };
            json!({"row": c.row, "col": c.column, "row_span": c.row_span,
                   "col_span": c.column_span, "state": state, "run_indices": runs})
        }).collect::<Vec<_>>(),
    })
}

fn holdout() {
    // All truth and values are fixtures. The algorithm receives only numbered
    // intervals and explicit geometry, never expected assignments or strings.
    let cases: Vec<Case> =
        serde_json::from_str(include_str!("../../../research/layout-md/m6c/holdout.json")).unwrap();
    let mut result = Vec::new();
    for c in cases {
        let edges: Vec<_> = c
            .strokes
            .iter()
            .map(|&[from, to]| Stroke { from, to })
            .collect();
        let runs: Vec<_> = c
            .runs
            .iter()
            .enumerate()
            .map(|(i, (bounds, _))| Run {
                bounds: *bounds,
                elements: vec![i],
                merge_witness: true,
            })
            .collect();
        let result_once = || reconstruct(&edges, &runs, c.native_coverage_proved);
        let got = result_once();
        let placed: std::collections::BTreeSet<_> = got
            .tables
            .iter()
            .flat_map(|t| t.cells.iter())
            .filter_map(|cell| {
                if let CellContent::Elements(ids) = &cell.content {
                    Some(ids.iter().copied())
                } else {
                    None
                }
            })
            .flatten()
            .collect();
        let start = Instant::now;
        let mut sample: Vec<_> = (0..256)
            .map(|_| {
                let t = start();
                std::hint::black_box(result_once());
                t.elapsed().as_nanos()
            })
            .collect();
        sample.sort_unstable();
        result.push(json!({
            "id": c.id,
            "tables": got.tables.iter().map(table_json).collect::<Vec<_>>(),
            "literal_run_indices": (0..runs.len()).filter(|i| !placed.contains(i)).collect::<Vec<_>>(),
            "abstained": got.abstained,
            "algorithm_p50_ns": sample[127],
            "algorithm_p95_ns": sample[243],
        }));
    }
    println!("{}", serde_json::to_string_pretty(&result).unwrap());
    #[cfg(target_os = "linux")]
    if let Ok(status) = std::fs::read_to_string("/proc/self/status")
        && let Some(hwm) = status.lines().find(|line| line.starts_with("VmHWM:"))
    {
        eprintln!("{hwm}");
    }
}

fn native(paths: impl Iterator<Item = String>) {
    for path in paths {
        let bytes = std::fs::read(path).expect("read synthetic PDF");
        let start = Instant::now();
        match pdf::extract(bytes) {
            Ok(p) => {
                let elapsed = start.elapsed().as_micros();
                let start = Instant::now();
                let document = Document::from_pdfcraft(&p).expect("projection evidence");
                println!(
                    "{}",
                    json!({
                        "admitted": true,
                        "pages": document.pages().len(),
                        "tables": document.pages().iter().map(|p| p.tables.len()).sum::<usize>(),
                        "native_extraction_us": elapsed,
                        "geometry_and_grid_us": start.elapsed().as_micros(),
                        "projection_matches": document.matches(&p.text),
                    })
                );
            }
            Err(reason) => println!("{}", json!({"admitted": false, "refusal": reason})),
        }
    }
}

fn main() {
    let mut args = std::env::args().skip(1);
    match args.next().as_deref() {
        Some("--holdout") => holdout(),
        Some("--native") => native(args),
        _ => panic!("expected --holdout or --native <synthetic PDF paths>"),
    }
}
