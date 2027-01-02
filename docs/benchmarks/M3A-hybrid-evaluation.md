# M3A — Hybrid TXT evaluation

The production Rust detector reached **96.14% precision, 97.39% exact recall, 96.76% F1 and 99.23% sensitive-character coverage** on the frozen M2B holdout. It recovered 224 of 230 exact typed occurrences and substituted 3,713 of 3,742 marked code points. Two occurrences were completely missed and four were fully substituted under a different category. All 35 holdout artifacts and 85 development artifacts round-tripped byte-for-byte. The holdout exceeded the 99% coverage objective and fell 0.61 percentage points short of 98% exact recall. [Machine-readable metrics, timings and occurrence errors](m3a/results.json)

## Method

The pinned M2 graph and tokenizer ran with ORT 1.24.3, four CPU threads, the original 13 GLiNER labels and a strict score cutoff above 0.55. Production rules, overlap handling, propagation, allocation, rewrite and inverse checking ran through `anonym_core::txt::process`. A fixed synthetic seed and a fresh session per document made assignment reproducible. The 85-document development split informed implementation. The detector was fixed before the 35-document family-disjoint holdout run. The final capture reran that detector after adding immutable artifact dictionary revisions, reserving distinct generated person surnames and tightening restoration boundaries. It returned identical holdout detections.

The four input files matched the M2B freeze manifest. Scoring uses M2B's exact typed byte spans, union of sensitive Unicode code points and distinct substituted code points outside annotations. The table compares all configurations using all 230 annotated holdout occurrences, including rule-only categories. A wrong category with the exact interval counts as a false positive and false negative while covering the sensitive text. [Scorer](https://github.com/XavBertrand/pseudocraft/blob/04a9f180c3d0b7ffab8f77d5c833211015ca47ce/tools/m3a/evaluate.py) · [Freeze manifest](https://github.com/XavBertrand/pseudocraft/blob/04a9f180c3d0b7ffab8f77d5c833211015ca47ce/tools/m2b/frozen.sha256) · [M2B protocol and baseline](M2B-detection-quality.md)

## Same holdout scope

| Configuration | Precision | Exact recall | F1 | Character coverage | Complete / partial misses | Strict FP / no overlap | Non-sensitive code points substituted |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| M2B reference model at 0.55 | 85.06% | 64.35% | 73.27% | 75.68% | 61 / 7 | 26 / 5 | 75 |
| M2B selected model | 85.06% | 64.35% | 73.27% | 75.41% | 61 / 6 | 26 / 5 | 75 |
| M2B selected model plus rules | 90.00% | 86.09% | 88.00% | 93.93% | 15 / 2 | 22 / 5 | 75 |
| M2B selected model plus rules and propagation | 90.09% | 86.96% | 88.50% | 94.39% | 13 / 2 | 22 / 5 | 75 |
| **M3A production hybrid** | **96.14%** | **97.39%** | **96.76%** | **99.23%** | **2 / 0** | **9 / 5** | **40** |

M3A gained 24 exact occurrences and covered 181 more code points than the M2B combined probe. Strict false positives fell from 0.63 to 0.26 per document. Five false positives had no sensitive overlap and substituted 40 non-sensitive code points. The remaining four were wrong categories with exact boundaries. The separate development split scored 99.35% precision, 97.23% exact recall, 98.28% F1 and 98.53% coverage across 470 annotations. It had 11 complete misses, zero partial misses, three strict false positives and 13 non-sensitive code points substituted.

## Holdout by category

| Category | Support | TP | FP | FN | Precision | Recall | F1 | Coverage |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| Address | 15 | 15 | 0 | 0 | 100.00% | 100.00% | 100.00% | 100.00% |
| Case ID | 15 | 15 | 0 | 0 | 100.00% | 100.00% | 100.00% | 100.00% |
| Date | 5 | 5 | 0 | 0 | 100.00% | 100.00% | 100.00% | 100.00% |
| Email | 10 | 10 | 0 | 0 | 100.00% | 100.00% | 100.00% | 100.00% |
| IBAN | 5 | 5 | 0 | 0 | 100.00% | 100.00% | 100.00% | 100.00% |
| License plate | 5 | 5 | 0 | 0 | 100.00% | 100.00% | 100.00% | 100.00% |
| Location | 15 | 15 | 1 | 0 | 93.75% | 100.00% | 96.77% | 100.00% |
| NIR | 5 | 5 | 0 | 0 | 100.00% | 100.00% | 100.00% | 100.00% |
| Organization | 40 | 35 | 0 | 5 | 100.00% | 87.50% | 93.33% | 97.22% |
| Passport | 5 | 5 | 0 | 0 | 100.00% | 100.00% | 100.00% | 100.00% |
| Person | 70 | 69 | 8 | 1 | 89.61% | 98.57% | 93.88% | 98.56% |
| Phone number | 20 | 20 | 0 | 0 | 100.00% | 100.00% | 100.00% | 100.00% |
| SIREN | 5 | 5 | 0 | 0 | 100.00% | 100.00% | 100.00% | 100.00% |
| SIRET | 5 | 5 | 0 | 0 | 100.00% | 100.00% | 100.00% | 100.00% |
| URL | 5 | 5 | 0 | 0 | 100.00% | 100.00% | 100.00% | 100.00% |
| Username | 5 | 5 | 0 | 0 | 100.00% | 100.00% | 100.00% | 100.00% |
| Credit card | 0 | 0 | 0 | 0 | — | — | — | — |
| Generic bank account | 0 | 0 | 0 | 0 | — | — | — | — |

All marked transcript logins, surname-only cartouche references and multiline addresses were recovered. The two complete misses were the organization “Canopée Lilas” and the decomposed person name “Loïc Dorséclat” in separate mobility records. Four other organization mentions were fully replaced under person or location. All five unrelated substitutions came from “Personne” in one negative-control template family. The JSON includes their original byte ranges, overlaps and uncovered code point counts. Similar wording among the five variants of each family limits generalization. Reserve a fresh independently annotated evaluation set for subsequent confidentiality work. [Frozen holdout](../../tests/fixtures/gliner/m2b/holdout.json) · [Occurrence-level results](m3a/results.json)

## Headless performance

The release capture ran on Ubuntu 24.04.3 in WSL2 on an Intel Core i5-14600KF, with Rust 1.100.1. Linux seccomp denied socket creation, connection, binding and listener syscalls during the holdout. The harness verified socket denial before executing the benchmark. The native asset checks and model load took **2.96 s**. Peak headless RSS was **1,883 MiB** from GNU time. The first holdout document took 101.28 ms including initial rule setup. Steady-state results vary with chunk count and content.

| Operation and sample | Median | P95 | Maximum |
| --- | ---: | ---: | ---: |
| End-to-end TXT, 35 holdout documents up to 1,247 bytes | 97.66 ms | 331.37 ms | 386.51 ms |
| End-to-end TXT, 85 development documents up to 1,569 bytes | 93.23 ms | 358.68 ms | 482.32 ms |
| Restoring wrapped responses, 245 holdout trials up to 2,623 bytes | 3.91 µs | 7.49 µs | 15.19 µs |
| Restoring wrapped responses, 595 development trials up to 3,261 bytes | 3.05 µs | 6.67 µs | 11.52 µs |

TXT timing includes inference, rules, propagation, allocation, byte rewrite and inverse verification. The response timing restores two copies of the emitted document surrounded by ordinary French text and punctuation. All 840 trials verified literal output and occurrence counts. These are small synthetic inputs and one development machine. Native Windows, WebView2 process-tree memory, long-file latency and reference office PC qualification remain open. [M3A verification](../milestones/M3A-tasks.md)

## Reproduce

```bash
sha256sum -c tools/m2b/frozen.sha256
cargo build --locked --release -p anonym-core --features native --example m3a_synthetic
target/release/examples/m3a_synthetic "$PSEUDOCRAFT_MODEL_DIR" "$PSEUDOCRAFT_RUNTIME" dev > /tmp/m3a-dev.json
target/release/examples/m3a_synthetic "$PSEUDOCRAFT_MODEL_DIR" "$PSEUDOCRAFT_RUNTIME" holdout > /tmp/m3a-holdout.json
PYTHONDONTWRITEBYTECODE=1 python3 tools/m3a/evaluate.py /tmp/m3a-dev.json /tmp/m3a-holdout.json --environment 'Local headless release run'
```
