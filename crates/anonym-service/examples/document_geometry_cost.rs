//! Synthetic-only microbenchmark of the native adapter, not end-to-end OCR.
use anonym_service::{
    document_geometry::Document,
    pdf::{Origin, Projection, Span},
};
use sha2::{Digest, Sha256};
use std::{hint::black_box, time::Instant};

fn projection(pages: usize) -> Projection {
    let mut result = Projection {
        text: String::new(),
        spans: Vec::new(),
        warnings: Vec::new(),
        viewports: Vec::new(),
        native_rules: Vec::new(),
    };
    let mut push = |page, text: &str, origin| {
        let start = result.text.len();
        result.text.push_str(text);
        result.spans.push(Span {
            start,
            end: result.text.len(),
            page,
            origin,
        });
    };
    for page in 0..pages {
        if page != 0 {
            push(page, "\n\n", Origin::PageBreak);
        }
        for y in 0..12 {
            for (x, ch) in "Énergie ﬁctive 12,40 EUR note e\u{301}".char_indices() {
                let (x, y) = (x as f32 * 4., y as f32 * 10.);
                push(
                    page,
                    ch.encode_utf8(&mut [0; 4]),
                    Origin::Glyph {
                        quad: [[x, y], [x + 3., y], [x + 3., y + 6.], [x, y + 6.]],
                    },
                );
            }
            push(page, "\n", Origin::LineBreak);
        }
    }
    result
}

fn main() {
    let a: Vec<_> = std::env::args().skip(1).collect();
    assert!(
        matches!(a.as_slice(), [mode, _, pages, _, iterations, _] if mode == "--mode" && pages == "--pages" && iterations == "--iterations")
    );
    let candidate = match a[1].as_str() {
        "baseline" => false,
        "candidate" => true,
        _ => panic!("expected baseline or candidate"),
    };
    let pages: usize = a[3].parse().unwrap();
    let rounds: usize = a[5].parse().unwrap();
    assert!((1..=250).contains(&pages) && (1..=100_000).contains(&rounds));
    let run = || {
        let p = projection(black_box(pages));
        let hash = Sha256::digest(p.text.as_bytes());
        if candidate {
            let d = Document::from_pdfcraft(&p).unwrap();
            black_box(d);
        }
        black_box(p);
        hash
    };
    black_box(run());
    let mut duration = Vec::with_capacity(rounds);
    let mut hash = None;
    for _ in 0..rounds {
        let start = Instant::now();
        hash = Some(run());
        duration.push(start.elapsed().as_nanos());
    }
    let peak = std::fs::read_to_string("/proc/self/status")
        .ok()
        .and_then(|status| {
            let line = status.lines().find(|line| line.starts_with("VmHWM:"))?;
            let kib: usize = line.split_whitespace().nth(1)?.parse().ok()?;
            kib.checked_mul(1024)
        });
    println!(
        "{}",
        serde_json::json!({
            "warm_ns_per_document": duration,
            "projection_sha256": format!("{:x}", hash.unwrap()),
            "peak_resident_bytes": peak,
        })
    );
}
