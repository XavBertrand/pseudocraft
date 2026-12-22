# PseudoCraft project state

Updated 2026-12-22. **M4 is the active release gate for the standalone TXT MVP.** M2 is accepted for native CPU inference feasibility and backend selection. M2B is reviewed, M3A is implemented and verified on WSL2, and M3B integrated the experimental native Windows TXT workflow. [Roadmap](roadmap.md) · [M4 acceptance](milestones/M4-tasks.md)

## Name dictionary (experimental, 2026-12-22)

- A separate `names-dictionary` build reviews names, places, organizations, numbers and birth dates as one map over GLiNER2.5 C11 detection, TXT only. Its data lists ship with their notices ([names](../crates/anonym-core/data/names/LICENSES.md), [places](../crates/anonym-core/data/places/LICENSES.md)). [Limits](supported-formats.md)
- The lexical CP4 review was removed. Dictionaries it wrote are still read and restored; a saved setting naming it reads as the default detector.
- It is not qualified for production. It does not change the M4 gate or the N0, S2 and standard C11 profiles.

## Verified M2 baseline

- Use direct `ort` plus Hugging Face `tokenizers`, the pinned GLiNER checkpoint and four CPU threads initially. The NFD score shift comes from the experimental gline-rs splitter. Direct `ort` matches Python ONNX for the NFD case and needs no fix.
- The developer confirmed disconnected Windows execution on the same PC as WSL2 Ubuntu. Developer-reported hardware is an Intel Core i5-14600K, 64 GB RAM and Windows 11 x64, with CPU-only inference. The raw WSL report identifies the CPU as i5-14600KF.
- Offline direct `ort` recorded 12 cases, 84 timings, a 49.5997 ms warm median, 2162.6856 ms initialization and 1885.51 MiB peak headless working set. JSON verification matched the earlier asset hashes and all 34 detections and scores. The original synthetic corpus measured 75.76% recall, with eight misses among 33 targets. [Benchmark evaluation](benchmarks/M2-gliner-evaluation.md) · [Offline report](benchmarks/results/direct-windows-offline.json)

## Reviewed M2B results

- The 120-document corpus contains 700 manually marked synthetic occurrences with a frozen, family-disjoint holdout. M2B evaluated four joint prompts, threshold sweeps, category overrides, structured rules and conservative propagation using the provisioned model on four CPU threads. [M2B report](benchmarks/M2B-detection-quality.md) · [M2B checklist](milestones/M2B-tasks.md)
- The development-selected 0.60 cutoff with organization at 0.55 and location at 0.20 matched the M2 reference at 75.90% model-scope exact holdout recall. Character coverage was 84.82% versus 85.12% for the reference. Keep the M2 labels and uniform 0.55 as the initial integration setting and prioritize structured rules.
- The isolated combined probe reached 86.96% holdout exact recall and 94.39% sensitive character coverage on the full sensitive scope. GLiNER-only, hybrid recall and coverage objectives remain open. M3 priorities include structured rules, address and login detection, token-aware overlapping chunks, and corroborated document-wide propagation. [Holdout results](benchmarks/m2b/holdout.json)
- Eleven chunks matched isolated Python decisions across 95 comparisons. Rust rejected a 385-word fragment that Python truncated, and a stress address crossed a disjoint chunk seam. Production encoder limits, chunk recovery, integrated detection, reversible rewriting and the application memory check including WebView2 were queued for M3. Office PC performance remains M6. [Parity evidence](benchmarks/m2b/parity.json) · [Traceability matrix](requirements-traceability.md)

## M3A headless TXT engine

- The Rust core performs pinned offline inference, deterministic rules, conflict-aware propagation, checked pseudonym assignment, UTF-8 rewriting and exact restoration. It returns a verified artifact linked to an in-memory dictionary revision. The M3A milestone exercised the engine headlessly. [M3A checklist](milestones/M3A-tasks.md)
- On the 35-document frozen M2B holdout, M3A measured 96.14% precision, 97.39% exact recall, 96.76% F1 and 99.23% sensitive-character coverage. Two complete misses remain. All 120 synthetic documents across both splits round-tripped exactly. The holdout met the character coverage objective and fell short of the exact recall objective. [Evaluation](benchmarks/M3A-hybrid-evaluation.md)
- TXT production readiness requires native Windows workflow acceptance and confidentiality evidence on fresh independently marked samples. Office formats, protected persistence and reference office PC qualification retain their later gates. [Roadmap](roadmap.md) · [Traceability](requirements-traceability.md)

## M3B Windows TXT experimental

- The separate experimental build asynchronously loads the pinned CPU model, reviews UTF-8 TXT before rewrite, exports only verified results to new files, and restores responses using each artifact’s in-memory dictionary revision. The Windows demo build and development browser preview remain available as explicit mocks. [M3B checklist and provisioning](milestones/M3B-tasks.md)
- Both Windows x64 release variants were linked from WSL with the MSVC target. Twenty-six Rust tests passed natively, including the real model and Windows export identity checks. The assembled experimental app reached model-ready status on Windows with WebView2, then closed normally with an empty workspace. [Verification and performance procedure](milestones/M3B-tasks.md#statut-de-vérification)
- The full interactive Windows checklist still covers drag-and-drop, native picker and Save As, Explorer and clipboard, close with active sessions, disconnected operation and workload timing. The experimental workflow packages the executable and native runtime. First-run cache provisioning depends on the pinned model release being published and anonymously accessible. [Windows CI](../.github/workflows/windows-experimental.yml)
