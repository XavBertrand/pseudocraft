//! Offline metrics on one invented case. No user files are accepted.
#[cfg(feature = "native")]
use anonym_core::{
    inference::direct::ProductionModel,
    txt::{ReviewDecision, TxtSession},
};
#[cfg(feature = "native")]
use std::{path::Path, time::Instant};

#[cfg(feature = "native")]
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let a: Vec<_> = std::env::args_os().skip(1).collect();
    let [model_dir, runtime] = a.as_slice() else {
        return Err("Usage: school_fields_metrics MODEL_DIR ONNX_RUNTIME".into());
    };
    let source = include_str!("../tests/fixtures/school_fields.txt");
    let rows = [0, 1, 2, 3, 4, 5, 8, 9, 12];
    let expected_ranges: Vec<_> = source
        .split_inclusive('\n')
        .scan(0usize, |start, row| {
            let line = *start;
            *start += row.len();
            Some((line, row))
        })
        .enumerate()
        .filter(|(i, _)| rows.contains(i))
        .map(|(_, (line, row))| {
            (
                line + row.find(" : ").unwrap() + 3,
                line + row.trim_end().len(),
            )
        })
        .collect();
    let mut model = ProductionModel::load(Path::new(model_dir), Path::new(runtime))?;
    let mut timing = Vec::new();
    for index in 0..6 {
        let t = Instant::now();
        let mut session = TxtSession::with_seed([42; 32]);
        let mut report = session.detect(source.as_bytes(), &mut model)?;
        let plan = session.prepare_review(source.as_bytes(), &mut report)?;
        let decisions = plan.pending.len();
        report.resolve_review(&plan, &vec![ReviewDecision::Keep; decisions])?;
        let expected = report
            .entities
            .iter()
            .filter(|e| {
                let r = e.span();
                expected_ranges.contains(&(r.start, r.end))
            })
            .count();
        let outside_target = report
            .entities
            .iter()
            .filter(|e| {
                let r = e.span();
                !expected_ranges
                    .iter()
                    .any(|(l, h)| *l < r.end && r.start < *h)
            })
            .count();
        let partial = report.entities.len() - outside_target - expected;
        let result = session.rewrite(source.as_bytes(), report)?;
        let output = std::str::from_utf8(&result.bytes)?;
        let row_value = |row: usize| {
            output
                .lines()
                .nth(row)
                .unwrap()
                .split_once(" : ")
                .unwrap()
                .1
        };
        let given = row_value(1).split_whitespace().next().unwrap();
        let surname = row_value(1).split_whitespace().next_back().unwrap();
        let teacher = row_value(5).split_whitespace().next_back().unwrap();
        let coherent = [
            given.to_lowercase() == row_value(8).to_lowercase() && row_value(8) != "maëlle",
            format!("{surname} {given}").to_lowercase() == row_value(12).to_lowercase()
                && row_value(12) != "VALDOMBRE Maëlle",
            teacher == row_value(9) && row_value(9) != "Auberoche",
        ]
        .into_iter()
        .filter(|v| *v)
        .count();
        let exact_restore = result.restore(output).plain_text == source;
        timing.push(t.elapsed().as_secs_f64() * 1000.);
        if index == 0 {
            println!(
                "exact {expected}/9; partial {partial}; outside {outside_target}; decisions {decisions}; coherent {coherent}/3; restore {exact_restore}"
            );
        }
    }
    let warm = &mut timing[1..];
    warm.sort_by(f64::total_cmp);
    println!(
        "over five warm runs (ms): median {:.1}, max {:.1}",
        warm[2], warm[4]
    );
    Ok(())
}

#[cfg(not(feature = "native"))]
fn main() {
    eprintln!("Pass --features native.");
}
