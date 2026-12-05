# Synthetic school-report regression kit

The contents are invented and no private source document, real school logo, or
real relationship between an individual, address, identification number and
date was copied. The generated PDF fixtures contain no hidden text, signature, embedded
documents or active actions.

| Fixture | Known ground truth |
| --- | --- |
| `native-text-control.pdf` | Three text-native pages. A borderless table continues across the pages, two numbered results per page. |
| `native-decorated-table.pdf` | The same text operators and coordinates as the control, plus a small text-free geometric JPEG logo on every page. OCR of the logo is not needed. |
| `mixed-annex.pdf` | A native heading above a separate JPEG region that really does encode four lines of text. The raster region is painted first and does not overlap native text. |

The manifest gives each file's hash, table header and exact row/column references, known
non-sensitive controls (e.g. decimal grades), and identity clusters. It includes a
student's accented signed spelling, inverse-order and uppercase forms and first-name
reference; a teacher's complete and abbreviated forms; an institution, school
identifier and street address. The synthetic period date is 5 March 2026; the
synthetic birth date is 10 September 2014, so the age printed on that report is 11.
Keep this semantic assertion separate from detection: increasing/decreasing a date
string without a justified policy for dependent facts is not a passing result.

## Generate and qualify locally

Only human-readable source and the expected synthetic manifest are committed.
Do not add the PDFs to Git. To keep copies for manual tests, use
`generate.py --output /absolute/path/outside-the-repository`.

Generate only with Python 3.11+ and `Pillow==13.0.0` using the vendored DejaVu Sans
font, or verify byte reproduction with `--check`:

```sh
python3 crates/anonym-service/tests/fixtures/school-report/generate.py --check
cargo test --locked -p anonym-service --features ocr-preview --lib school_strict_hybrid_plans
```

The Rust test uses a compact, entirely in-memory three-page table with a
decorated twin. It needs no Python and verifies the production strict native
extraction, exact cell geometry, and the hybrid planning. It does not prove
how the running LPAC worker recognizes a mixed page under Windows.

To compare production OCR preview implementations, build the release example
at each commit (same machine, runtime, models and thread policy):

```sh
cargo build --locked --release -p anonym-service --features ocr-preview --example ocr_preview
python3 crates/anonym-service/tests/fixtures/school-report/evaluate.py \
  target/release/examples/ocr_preview /absolute/pinned/model/directory /absolute/pinned/onnxruntime-library
```

This harness generates **only synthetic PDFs in a temporary directory** for the example
CLI. It summarizes elapsed time, verified native vs total recognized lines,
extra/omitted lines relative to the no-logo control, exact-once mixed anchors
and the exact position/text of candidate table cells. Candidate cells on an
OCR review page are not the same as a qualified table in the exported PDF.
An initial older Linux compatibility-reader smoke already demonstrated
that a text-free logo may generate an OCR punctuation line and force
recognition overhead. Re-run the harness for final before/after numbers;
it tests the **strict PDFCraft** entry, not the Windows LPAC route.

Additional Windows application acceptance: open the same documents in the
unified picker, count clicks to the entity review without manually navigating,
examine the original/recognized comparison, then check whether the sensitive
cluster, residual anchors, subject/grade/teacher links and age relation survive
pseudonymization and the eventual PDF reconstruction. Record timing,
manual decisions and false positives separately for extraction, entity review
and actual export. None of these metrics can be inferred from native line count
or from the presence of a candidate table.
