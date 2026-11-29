# PseudoCraft project state

Updated 2026-11-29. **M2 is accepted for native CPU inference feasibility and backend selection.** M2B is planned and awaits implementation. M3 stays gated on M2B review. [Roadmap](roadmap.md) · [M2 checklist](milestones/M2-tasks.md)

## Verified M2 baseline

- Use direct `ort` plus Hugging Face `tokenizers`, the pinned GLiNER checkpoint and four CPU threads initially. The NFD score shift comes from the experimental gline-rs splitter. Direct `ort` matches Python ONNX for the NFD case and needs no fix.
- The developer confirmed disconnected Windows execution on the same PC as WSL2 Ubuntu. Developer-reported hardware is an Intel Core i5-14600K, 64 GB RAM and Windows 11 x64, with CPU-only inference. The raw WSL report identifies the CPU as i5-14600KF.
- Offline direct `ort` recorded 12 cases, 84 timings, a 49.5997 ms warm median, 2162.6856 ms initialization and 1885.51 MiB peak headless working set. JSON verification matched the earlier asset hashes and all 34 detections and scores. The original synthetic corpus measured 75.76% recall, with eight misses among 33 targets. [Benchmark evaluation](benchmarks/M2-gliner-evaluation.md) · [Offline report](benchmarks/results/direct-windows-offline.json)

## M2B handoff

- Reuse the five SHA-256-verified assets at `~/.local/share/pseudocraft/models/gliner_multi_pii-v1/1fcf13e85f4eef5394e1fcd406cf2ca9ea82351d/`. Keep the Python reference at `/home/xavier/PycharmProjects/AnonymApp` read-only. [Asset verification](benchmarks/M2-gliner-evaluation.md#local-model-assets)
- Begin with the M2B checklist. Define metrics and separate tuning and independent holdout data before changing thresholds or labels. Report sensitive-character coverage, exact spans and per-category errors, then recommend deterministic rules for M3. [M2B checklist](milestones/M2B-tasks.md)
- Deferred checks remain open. M2B covers broader model parity and quality, M3 covers full application memory including WebView2, and M6 covers reference office PC performance. Quantization and further inference performance optimization remain optional. [Traceability matrix](requirements-traceability.md)
