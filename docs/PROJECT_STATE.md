# PseudoCraft project state

Updated 2026-11-29. M1 Windows startup and visual acceptance is recorded in the [M1 checklist](milestones/M1-tasks.md). M2 native Windows inference is verified. Full M2 acceptance remains open and M3 is gated.

## M2 results

- Selected direct `ort` plus Hugging Face `tokenizers` as the production inference backend. The headless probe uses local CPU assets, with gline-rs available as an experimental comparison.
- Both Windows x64 runs matched the pinned model, tokenizer and primary ONNX Runtime DLL hashes. They matched all 34 labels and UTF-8 spans across 12 synthetic cases and reproduced their respective WSL scores.
- Direct `ort` measured 44.6233 ms warm median and 1974.05 ms initialization, compared with 48.8688 ms and 2117.12 ms for gline-rs. Direct `ort` had a lower median on every Windows case. Both peaked at about 1885.6 MiB of headless working set. WSL measurements are comparable.
- An isolated splitter substitution reproduced the gline-rs NFD scores. Direct `ort` matches Python ONNX for the decomposed-accent span and requires no fix for this case. Synthetic model recall was 75.76% with 8 misses among 33 targets.
- Native MSVC CI built and tested the benchmark and uploaded artifact `15321720035` in [Actions run 46288880795](https://github.com/XavBertrand/pseudocraft/actions/runs/46288880795). The acceptance update verified the JSON reports, ran eight release Rust tests and ran the pinned-graph Unicode test separately.

## Open acceptance checks

Confirm the disconnected Windows run and record hardware and OS details for the same-PC comparison and reference 8 GB class. Agree on holdout and parity tolerances, then verify full tensors, near-threshold decisions, encoder and chunk limits, and holdout quality. Record cold/warm memory and available shell startup and synthetic restoration timing. The application-wide memory objective needs an integrated process-tree measurement including WebView2.

The historical Python wrapper used an unpinned model ID. The recovered checkpoint and tokenizer revisions are pinned for M2, and the reproduced graph stays outside Git. The Python reference at `/home/xavier/PycharmProjects/AnonymApp` is read-only.

## Evidence

- [M2 checklist](milestones/M2-tasks.md), [roadmap](roadmap.md) and [traceability matrix](requirements-traceability.md)
- [Benchmark evaluation](benchmarks/M2-gliner-evaluation.md), [Windows direct](benchmarks/results/direct-windows.json), [Windows gline-rs](benchmarks/results/gline-windows.json) and [WSL data](benchmarks/M2-gliner-results.json)
- [Core inference contract](../crates/anonym-core/src/inference.rs), [headless benchmark](../crates/gliner-bench/src/main.rs) and [model asset manifests](../tools/m2/)
