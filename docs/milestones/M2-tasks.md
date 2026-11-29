# M2 native inference evaluation

- [x] Recover the cached checkpoint and tokenizer. Pin both revisions and hash the source artifacts. The historical Python wrapper used an unpinned model ID.
- [x] Reproduce the CPU FP32 export with matching hashes in an isolated Python environment. Keep the graph outside Git.
- [x] Run both release Rust candidates on one graph and compare with Python PyTorch and ONNX Runtime at entity and score level.
- [x] Check UTF-8 spans, chunk coverage, independent synthetic annotations and fail-closed paths. Verify the real-model Unicode regression with the pinned graph.
- [x] Record WSL release timings, peak RSS and asset sizes.
- [x] Select direct ort with Hugging Face tokenizers from measured parity, Unicode score stability and a smaller dependency graph.
- [x] Add and lint a separate native Windows x64 benchmark artifact workflow.
- [x] Confirm a successful native Windows CI build and downloadable benchmark artifact. Run 46288880795 passed on windows-2022 and uploaded artifact 15321720035, `PseudoCraft-M2-GLiNER-Windows-x64`.
- [x] Verify native Windows x64 startup and inference for both adapters, asset fingerprints, and the 34 matching detections. Record initialization, warm latency and peak working set.
- [x] Compare the Windows and WSL reports using the same corpus and settings. Verify the NFD score difference and Python parity of direct `ort` for that case.
- [ ] Confirm the Windows run with networking disconnected. Record the CPU SKU, RAM, Windows version/build and whether the Windows and WSL runs used the same PC. Qualify the reference 8 GB office configuration.
- [ ] Agree on holdout cases and parity tolerances for qualification. Verify full tensor parity, decisions around the cutoff, encoder and chunk limits, and holdout precision/recall. The existing corpus covers a four-chunk document, an over-target unbroken paragraph and the NFD span.
- [ ] Record cold/warm memory and available Windows shell startup and synthetic restoration timings.

Native Windows inference is verified. Full M2 acceptance remains open and M3 stays gated. The application-wide 2 GB objective requires a later process-tree measurement with inference and WebView2 running together. See the [evaluation](../benchmarks/M2-gliner-evaluation.md), [Windows direct](../benchmarks/results/direct-windows.json), [Windows gline-rs](../benchmarks/results/gline-windows.json) and [WSL results](../benchmarks/M2-gliner-results.json).
