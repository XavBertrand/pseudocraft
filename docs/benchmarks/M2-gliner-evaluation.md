# M2 GLiNER inference evaluation

**M2 accepted for native inference feasibility.** Direct `ort` plus Hugging Face `tokenizers` is the selected production backend, with the pinned GLiNER checkpoint and four CPU threads initially. Both candidates ran on Windows x64 and WSL CPU. Direct `ort` had the lower median on every case in the paired Windows runs and preserved Python ONNX scores within the precision of the recorded values. The developer confirmed successful disconnected Windows execution. [M2 checklist](../milestones/M2-tasks.md)

## Reference and provenance

The read-only Python reference is at commit `6634e5ab5c5a1d47f8d4d0f12a73f6b058c8b1c6`. Its wrapper selects `urchade/gliner_multi_pii-v1` without a revision. Its local cache contains one checkpoint snapshot at `1fcf13e85f4eef5394e1fcd406cf2ca9ea82351d` and the mDeBERTa tokenizer/backbone configuration at `a0484667b22365f84929a935b5e50a51f71f159d`. These are the recovered local artifacts. No historical execution log binds every earlier application run to these exact revisions. Both candidate graphs came from the verified cached weights. [GLiNER checkpoint](https://huggingface.co/urchade/gliner_multi_pii-v1/tree/1fcf13e85f4eef5394e1fcd406cf2ca9ea82351d) · [mDeBERTa tokenizer](https://huggingface.co/microsoft/mdeberta-v3-base/tree/a0484667b22365f84929a935b5e50a51f71f159d) · [Source hashes](../../tools/m2/source-assets.json)

| Stage | Recovered behavior |
| --- | --- |
| Loading and tokenization | GLiNER 0.2.25 with PyTorch 2.10.0, Transformers 5.1.0 and tokenizers 0.22.2. The checkpoint uses mDeBERTa, `markerV0`, first-subtoken pooling and span width 12. Python splits with Unicode `\w+(?:[-_]\w+)*\|\S`, preserves original text, prepends `<<ENT>>` and each label plus `<<SEP>>`, then uses pretokenized SentencePiece with word alignment. The original wrapper passes a CPU device. |
| Labels and cutoff | Person, organization, location, email, phone_number, iban, credit_card, bank_account, address, license_plate, passport, username, url. Default `preserve_dates=True` excludes dates. GLiNER threshold 0.55, flat greedy non-overlapping decoding, single label per span. [Shared benchmark protocol](../../tools/m2/protocol.json) |
| Limits and offsets | 384 input words before GLiNER filtering. Encoder declares 512 maximum position embeddings and the recovered tokenizer uses an unbounded model-length sentinel. Subtoken sequences and production limits still need stress testing. The wrapper targets 800 code points per chunk by grouping on speaker markers, then punctuation followed by whitespace. Chunks are contiguous with no overlap. An indivisible fragment may exceed 800. Python start/end are half-open code points. The benchmark validates and converts to half-open UTF-8 bytes before scoring. Native probes reject overlong word chunks explicitly. |
| Application filters | The Python wrapper normalizes labels, combines model, domain, contextual and regex detections, filters whitelists, checks structured values and applies per-type thresholds. Those include 0.6 for person/organization/location, 0.8 for MISC and 0.9 for several structured categories. It resolves overlaps by start then descending score. The benchmark applies only the model and its flat span decoder. It does not benchmark final application rules, masking or restoration. [Python migration audit](../migration-from-python.md) |

The FP32 opset-19 export uses GLiNER’s TorchScript exporter in a disposable Python environment. A separate state-dict load recorded zero missing or unexpected keys, and a repeat export with strict loading succeeded. Two exports reproduced the same SHA-256 for `model.onnx` and `tokenizer.json`. The encoder emitted tracing warnings for shape-dependent paths and the LSTM exporter cautioned about changing batch size. Measurements use batch size one and demonstrate the tested sequence shapes. The graph has six inputs, `input_ids`, `attention_mask`, `words_mask`, `text_lengths`, `span_idx` and `span_mask`, and one rank-four logits output. Both Rust adapters use that graph. The benchmark does not establish multi-document batch validity.

## Methods

- The [French synthetic corpus](../../tests/fixtures/gliner/fr-synthetic.json) has 12 cases and 36 hand-specified annotations. The 33 flat model targets include two contact spans also covered by rules. A nested location, a date preserved by policy and a deterministic-only SIREN have separate tracks. Exact matches on excluded tracks are outside the model score. The corpus exercises Unicode, NFD, apostrophes, hyphens, CRLF, repetitions, ambiguous entities, negative text, a four-chunk document and a 930-byte unbroken paragraph.
- Exact precision, recall and F1 require matching document, label and both UTF-8 offsets. Agreement separately checks text, offsets, label and confidence. Confidence deltas are for detections with matched boundaries and category.
- Run each engine in a separate process on WSL Ubuntu 24.04, kernel `6.18.58.1-microsoft-standard-WSL2`, Intel Core i5-14600KF, 20 visible logical CPUs, 31 GiB visible memory. Use four intra-op CPU threads, single inter-op thread or sequential execution, two warmups and seven timed repetitions per case, batch one. Report wall-clock median and nearest-rank p95 of 84 timed document calls per engine. Peak RSS is process high-water memory measured with `ru_maxrss` for Python and `VmHWM` for Rust.
- Rust uses optimized release builds with rustc 1.100.1. Both Rust paths use `ort 2.0.0-rc.9` loading the same ONNX Runtime 1.24.3 CPU library used by Python ONNX. Candidate A uses gline-rs 1.1.0, orp 1.0.0 and tokenizers 0.21.4. Candidate B uses tokenizers 0.22.2 and explicit input preparation and score decoding. No GPU provider was selected. Python initialization includes library imports and verification. Rust reports asset verification separately from CPU-session initialization. Initialization is a fresh process with a warm OS file cache.

## WSL results

See [machine-readable results](M2-gliner-results.json) for individual latencies, per-label quality and error spans.

| Path | Exact detections matching PyTorch | Max absolute score delta vs PyTorch | Precision | Recall | F1 |
| --- | ---: | ---: | ---: | ---: | ---: |
| Python PyTorch | 34 / 34 | 0 | 73.53% | 75.76% | 74.63% |
| Python ONNX Runtime | 34 / 34 | 0.00001794 | 73.53% | 75.76% | 74.63% |
| Rust gline-rs | 34 / 34 | 0.14405 | 73.53% | 75.76% | 74.63% |
| Rust direct ort | 34 / 34 | 0.00001797 | 73.53% | 75.76% | 74.63% |

All four engines emitted 34 spans and agreed on the exact text, offsets and categories. They scored 25 true positives, 9 false positives and 8 false negatives. Some annotation misses are paired with longer predictions including titles or descriptive nouns, such as `Me Élise d’Aubrecourt` and `Le cabinet Voûte Argentée`. There are also category confusions such as `Marine Chanterive` as an organization and `Nacre Sylvestre` as a location, and one false person detection on `parties`. The negative sample produced no entities. The four-chunk document and over-800-character paragraph had matching spans and chunk counts. These tests establish agreement on this corpus. Production recall, especially on unfamiliar inputs, remains open.

Python ONNX versus PyTorch changes confidence by at most 0.00001794 with no changed span decisions. The reported direct `ort` confidences differ from Python ONNX by at most 0.000000027. The same decomposed-accent score difference appears on both platforms. See [Unicode NFD](#unicode-nfd).

| Path | Init (ms) | First (ms) | Warm median (ms) | Warm p95 (ms) | Documents/s | Peak RSS (MiB) |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Python PyTorch | 5747.4 | 110.3 | 83.4 | 757.7 | 5.93 | 3144.6 |
| Python ONNX Runtime | 5421.1 | 57.3 | 47.4 | 587.2 | 8.90 | 2812.4 |
| Rust gline-rs | 1933.3 | 43.2 | 47.3 | 583.0 | 8.90 | 1879.7 |
| Rust direct ort | 1914.8 | 47.2 | 46.1 | 583.1 | 8.94 | 1880.0 |

| Path | Short median / p95 (ms) | Medium median / p95 (ms) | Long median / p95 (ms) |
| --- | ---: | ---: | ---: |
| Python PyTorch | 81.1 / 132.6 | 107.5 / 242.6 | 530.2 / 817.9 |
| Python ONNX Runtime | 45.6 / 53.0 | 68.4 / 105.3 | 421.4 / 615.6 |
| Rust gline-rs | 44.0 / 53.3 | 76.5 / 95.9 | 417.9 / 611.1 |
| Rust direct ort | 44.3 / 51.2 | 70.1 / 102.2 | 420.5 / 638.7 |

Rust asset verification took 590 ms for gline-rs and 602 ms for direct ort, reported separately from session initialization. The warm timing difference between the two Rust paths is small on this run. The Python paths show the larger change from PyTorch to ONNX. Short inputs are up to 120 bytes, medium 121–900 bytes and long 901 bytes or more.

The model is 1,157,108,162 bytes, the tokenizer 16,034,824 bytes and the measured WSL ONNX Runtime library 22,146,944 bytes. The Windows runtime manifest pins two DLLs totaling 16,142,392 bytes before licenses. On WSL the optimized benchmark executable is 8,236,288 bytes with both adapters and 6,342,608 bytes with direct inference alone. The inference process has no Tauri or Python dependency. Opt in to inference with `native` for direct ort. `candidate-a` adds the experimental gline-rs adapter and its upstream Hub-capable dependency stack. Keep the direct production dependency graph free of that optional path.

## Offline provisioning and reproduction

Store model files outside the repository. The source manifest pins revisions and SHA-256 digests. The exporter verifies source bytes before loading, adds no model download path and runs with Hugging Face offline flags. It writes a generated `integrity.json` alongside the graph and tokenizer. The [measured graph manifest](../../tools/m2/measured-graph.json) records the hashes from this evaluation. The Rust benchmark validates both asset fingerprints before loading the model, verifies the explicitly supplied ONNX Runtime library SHA-256, and disables ORT telemetry. A corrupt or missing asset fails before inference. Treat the expected manifest and DLL digest as trusted provisioning inputs. For packaging, ship a manifest from the reviewed release process and verify it against the release record.

### Local model assets

The verified files were copied from `/tmp/pseudocraft-m2/reproduced/` to `/home/xavier/.local/share/pseudocraft/models/gliner_multi_pii-v1/1fcf13e85f4eef5394e1fcd406cf2ca9ea82351d/`. Reuse this directory as the benchmark graph input. The SHA-256 hashes of all five files matched before and after copying. The model and tokenizer also match the pinned graph manifest. Verify the local copy from the repository root.

```bash
manifest="$PWD/tools/m2/local-model.sha256"
graph_dir="$HOME/.local/share/pseudocraft/models/gliner_multi_pii-v1/1fcf13e85f4eef5394e1fcd406cf2ca9ea82351d"
(cd "$graph_dir" && sha256sum -c "$manifest")
```

### Reproduce from source if needed

The benchmark used a disposable copy of the reference venv and two inspected Python source files. Use the reference cache or provision the same public snapshots into a private cache before disconnecting. For example, run these from the Rust repo root:

```bash
REF=/home/xavier/PycharmProjects/AnonymApp
B=$(mktemp -d)
HF_HUB=${HF_HUB_CACHE:-"${HF_HOME:-$HOME/.cache/huggingface}/hub"}
cp -a --reflink=auto "$REF/.venv" "$B/venv"
mkdir "$B/reference-copy"
cp "$REF/tmp/"{anonymizer,transformer_anonymizer}.py "$B/reference-copy/"
uv pip install --python "$B/venv/bin/python" --no-deps onnx==1.20.1 ml-dtypes==0.5.4
PYTHONDONTWRITEBYTECODE=1 "$B/venv/bin/python" tools/m2/export.py --hub "$HF_HUB" --output "$B/graph"
diff -u tools/m2/measured-graph.json "$B/graph/integrity.json"

for e in torch onnx; do
  PYTHONDONTWRITEBYTECODE=1 "$B/venv/bin/python" tools/m2/python_benchmark.py "$e" \
    --hub "$HF_HUB" --graph "$B/graph" --reference-copy "$B/reference-copy" --output "$B/$e.json"
done

cargo build --release --locked -p gliner-bench --features candidate-a
ORT="$B/venv/lib/python3.11/site-packages/onnxruntime/capi/libonnxruntime.so.1.24.3"
ORT_SHA=12e097b0705253189cd2cde73a091febefb7348edcfe606cd54aec010a4bab2b
for e in gline direct; do
  target/release/gliner-bench "$e" "$B/graph" "$ORT" "$ORT_SHA" "$B/$e.json" 4 2 7
done
python3 tools/m2/evaluate.py "$B/"{torch,onnx,gline,direct}.json --output "$B/comparison.json"
```

WSL `strace -f -e trace=network` recorded zero network syscalls for both Rust candidates over the corpus. The developer separately confirmed the disconnected Windows run.

The ORT library above was sourced from a wheel in the isolated development environment. Rust opens the native shared library directly. A Python installation is unnecessary to execute the binary with provisioned assets. Use the [source model](https://huggingface.co/urchade/gliner_multi_pii-v1), [backbone](https://huggingface.co/microsoft/mdeberta-v3-base) and [ONNX Runtime](https://github.com/microsoft/onnxruntime/blob/main/LICENSE) license and attribution files in a redistributable release. The source model card declares Apache-2.0 and the tokenizer card MIT. Record changes, retain notices, and confirm the exact release bundle obligations before redistribution of the model. M2 distributes only benchmark code and permits a CI artifact with Microsoft's runtime and notices. [Runtime manifest](../../tools/m2/runtime-assets.json)

### Native Windows benchmark

The separate [Windows benchmark workflow](https://github.com/XavBertrand/pseudocraft/blob/04a9f180c3d0b7ffab8f77d5c833211015ca47ce/.github/workflows/m2-gliner-bench.yml) builds and tests on native MSVC and stages the pinned CPU DLLs and their licenses. Select **M2 GLiNER benchmark executable → Run workflow** and record the selected commit. This benchmark workflow runs on manual dispatch. Download **PseudoCraft-M2-GLiNER-Windows-x64**. The workflow performs release build checks and headless tests. Its runner is outside the performance reference.

Copy the graph directory produced above to the Windows machine and extract the workflow artifact separately. Run from the extracted directory in PowerShell. Use the same PC as WSL and close other CPU-intensive jobs where practical.

```powershell
$graph = 'C:\path\to\graph'
$runtime = (Get-Content .\runtime-assets.json -Raw | ConvertFrom-Json -AsHashtable).windows
$sha = $runtime.files['onnxruntime/capi/onnxruntime.dll']
$expected = Get-Content .\measured-graph.json -Raw | ConvertFrom-Json -AsHashtable
foreach ($asset in $expected.GetEnumerator()) {
    $file = Join-Path $graph $asset.Key
    if ((Get-FileHash -LiteralPath $file -Algorithm SHA256).Hash.ToLowerInvariant() -ne $asset.Value.sha256) {
        throw "Model asset checksum mismatch: $($asset.Key)"
    }
}
Get-CimInstance Win32_Processor | Select-Object Name,NumberOfCores,NumberOfLogicalProcessors |
  ConvertTo-Json | Set-Content windows-cpu.json
Get-CimInstance Win32_OperatingSystem | Select-Object Caption,Version,BuildNumber |
  ConvertTo-Json | Set-Content windows-os.json
.\gliner-bench.exe gline $graph .\onnxruntime.dll $sha windows-gline.json 4 2 7
.\gliner-bench.exe direct $graph .\onnxruntime.dll $sha windows-direct.json 4 2 7
```

The script checks the graph hashes against the downloaded `measured-graph.json`. The Windows binary measures its own peak working set through Win32. The WSL cross-check stopped at unavailable MSVC tools, including `lib.exe`. The native MSVC CI build and desktop-independent benchmark artifact succeeded in [Actions run 46288880795](https://github.com/XavBertrand/pseudocraft/actions/runs/46288880795).

## Native Windows results

The [direct report](results/direct-windows.json) and [gline-rs report](results/gline-windows.json) record four threads, two warmups and seven timed calls per case. The global median and nearest-rank p95 use all 84 timed calls per engine.

| Path | Verify assets (ms) | Init (ms) | First (ms) | Warm median (ms) | Warm p95 (ms) | Peak working set (MiB) |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Rust direct ort | 899.36 | 1974.05 | 42.79 | 44.6233 | 597.71 | 1885.55 |
| Rust gline-rs | 899.03 | 2117.12 | 46.83 | 48.8688 | 602.34 | 1885.55 |

Direct `ort` had an 8.7% lower global median and a lower median on all 12 cases. Timed inference throughput was 9.00 documents/s for direct `ort` and 8.27 for gline-rs. Both reports record the same model, tokenizer and primary ONNX Runtime DLL fingerprints, matching the [graph](../../tools/m2/measured-graph.json) and [runtime](../../tools/m2/runtime-assets.json) manifests. The engines agreed on all 34 labels and half-open UTF-8 spans and reproduced their respective WSL scores. The paired Windows medians and p95s are within 3.4% of WSL, and peak working sets are about 6 MiB higher than WSL peak RSS.

The developer confirmed that Windows and WSL ran on the same physical development PC and reported an Intel Core i5-14600K, 64 GB RAM, Windows 11 x64 and Ubuntu under WSL2, with CPU-only inference. The raw WSL report identifies the CPU as i5-14600KF. The Windows JSON records family/model/stepping and omits the OS build and RAM.

In the [offline Windows run](results/direct-windows-offline.json), direct `ort` recorded 12 cases and 84 timed calls, a 49.5997 ms global warm median, 2162.6856 ms initialization, and 1885.51 MiB peak working set. All asset fingerprints and 34 detections, including scores, matched the earlier direct Windows run. The developer confirmed that the machine was disconnected from the internet during this run.

### Unicode NFD

| Span in `nfd` | UTF-8 bytes | Direct ort | gline-rs | Absolute difference |
| --- | --- | ---: | ---: | ---: |
| Élodie Brisval | `[12, 28)` | 0.8393359 | 0.98338956 | 0.14405366 |
| Jean-Noël d’Escambre | `[41, 64)` | 0.9937262 | 0.9967566 | 0.00303040 |
| Besançon | `[68, 77)` | 0.98533183 | 0.9860985 | 0.00076667 |

Python `\w` and the direct adapter split the original decomposed first name into `E`, U+0301 and `lodie`. The gline-rs default Rust regex treats the combining mark as a word character and passes one word to the tokenizer. That changes the pretokenized input, word alignment and word-indexed span tensors. In an isolated WSL run of the real-graph Unicode test, substituting just the gline-rs regex into the direct adapter reproduced all three gline-rs scores at the displayed precision. Both paths recover the original byte ranges, and all three scores stay above the benchmark cutoff of 0.55. The other 31 scores are identical across the Windows engines.

The shift is expected from the gline-rs splitter. Using gline-rs for Python parity would require a splitter correction because such shifts can affect threshold or overlap decisions. Direct `ort` already reproduces the Python ONNX confidence to recorded precision, so the selected backend requires no correctness fix for this case.

## Remaining limits

The synthetic corpus measures 75.76% model recall (8 misses among 33 targets). [M2B](../milestones/M2B-tasks.md) covers a larger independent holdout, tensor and near-threshold decision coverage, encoder and chunk limits, and detection quality. Production detection quality remains unqualified.

The roughly 1.84 GiB peak covers the headless process. M3 will measure the full desktop process tree with Tauri, WebView2 and inference active. M6 will qualify performance on a reference 8 GB office PC. Quantization and further inference performance optimization are optional future work.
