# M2 native inference evaluation

- [x] Recover the cached checkpoint and tokenizer. Pin both revisions and hash the source artifacts. The historical Python wrapper used an unpinned model ID.
- [x] Reproduce the CPU FP32 export with matching hashes in an isolated Python environment. Keep the graph outside Git.
- [x] Run both release Rust candidates on one graph and compare with Python PyTorch and ONNX Runtime at entity and score level.
- [x] Check UTF-8 spans, chunk coverage, independent synthetic annotations and fail-closed paths. Verify the real-model Unicode regression with the pinned graph.
- [x] Record WSL release timings, peak RSS and asset sizes.
- [x] Select direct ort with Hugging Face tokenizers from measured parity, Unicode score stability and a smaller dependency graph.
- [x] Add and lint a separate native Windows x64 benchmark artifact workflow.
- [ ] Confirm a successful native Windows CI build and downloadable benchmark artifact.
- [ ] Run the artifact on the developer's Windows 11 PC with verified assets and networking disconnected. Compare with WSL on the same hardware before opening M3.

See the [evaluation](../benchmarks/M2-gliner-evaluation.md) and [machine-readable results](../benchmarks/M2-gliner-results.json). The native Windows gate is open. The WSL MSVC cross-check stopped at C dependencies because the Windows toolchain required by `cc-rs` was unavailable.
