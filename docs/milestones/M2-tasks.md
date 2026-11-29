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
- [x] Verify the direct Windows report for the developer-confirmed disconnected run. Asset hashes and all 34 detections, including scores, match the earlier direct Windows run. [Offline report](../benchmarks/results/direct-windows-offline.json)
- [x] Keep the pinned GLiNER checkpoint and four CPU threads as the initial default. Copy and verify the five files in the permanent [local asset directory](../benchmarks/M2-gliner-evaluation.md#local-model-assets).

**M2 accepted for native CPU inference feasibility and backend selection.** The [evaluation](../benchmarks/M2-gliner-evaluation.md) records the developer-reported same-PC hardware and benchmark results. Production detection quality is still unqualified.

## Deferred checks

- [ ] M2B broader parity, including tensors, cutoff decisions and input limits, plus independent held-out detection quality.
- [ ] M3 full application memory including Tauri, WebView2 and inference.
- [ ] M6 performance on the reference 8 GB office PC.
- [ ] Optional future quantization and inference performance optimization.

M3 stays gated on [M2B review](M2B-tasks.md).
