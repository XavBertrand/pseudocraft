# M5B.5: generic native PDF extraction audit

This is a measurement tool, not a new import path. It uses the PDFCraft
revision already pinned by PseudoCraft (no desktop or service changes).
It reports counts and categorical diagnostics; it emits no document text,
reference text, input path, metadata values or raw parser errors.

## Reproduce

From the repository root, with the pinned Rust toolchain:

```sh
cargo build --locked --manifest-path tools/m5b-native-pdf/Cargo.toml --bin m5b-audit
cargo test --locked --manifest-path tools/m5b-native-pdf/Cargo.toml
python3 tools/m5b-native-pdf/audit-corpus.py --audit tools/m5b-native-pdf/target/debug/m5b-audit
```

The Python runner requires Poppler's `pdftotext` on PATH. It uses authored
reference text for the mixed, hidden-text and Unicode mapping fixtures, and
`pdftotext -layout` for the other fixtures. Temporary comparison text is
removed automatically. The Rust executable needs no Python or Poppler:

```sh
tools/m5b-native-pdf/target/debug/m5b-audit synthetic.pdf
tools/m5b-native-pdf/target/debug/m5b-audit synthetic.pdf --reference expected.txt
```

Add `.exe` on Windows. The reference is UTF-8 with form feeds between pages;
an optional final form feed is accepted. An exit code of 0 means the audit ran,
not that the document is safe to import. Exit 2 means no report was produced.
References compare exact text, text ignoring whitespace, and character
inventory. Inventory equality is not equivalence: order and word boundaries
still matter. Poppler is a comparison point, not ground truth.

Per-page signals include PDFCraft's full versus filtered glyph counts, Unicode
replacement characters and truncation, plus a bounded structural scan of text
operations, actually invoked images and nested Form XObjects, annotations and
vector paint. The scan does not evaluate visibility, font mapping validity,
annotation appearances, glyph programs or all paint semantics. The PDFCraft
filter also combines invisible and Figure-marked content. A quiet report
cannot certify that the extracted text is complete. Use synthetic fixtures only.

## Initial run (Linux)

The committed corpus contained **13 PDFs, 20 pages**. Four pages matched the
reference exactly, ten differed only in whitespace, four had the same
character inventory but a different sequence, and two had a different
inventory. Comparisons explain differences, not production admission.

- PDFCraft read both LibreOffice variants, including files the current
  application refuses. The DOCX round-trip's second page differs in order.
- In the Edge pair, both versions extracted the same amount of text and both
  differed in order on the table page. Tagging is not itself the blocker.
- The mixed page matches the native-text reference and still flags an image
  region. The hidden-text case loses its hidden glyphs with the filter.
- PDFCraft and Poppler agreed on the deliberately wrong Unicode map; an
  authored reference exposed the error. Keep independent font verification.
- In a separate local run on one synthetic Google Docs export (not committed),
  the raw PDFCraft output had the same character inventory as Poppler on all
  eight pages. Five table pages differed in sequence. Do not remove the
  cell-order handling already qualified in the Google Docs fix.

## Next gate, without OCR

Extend the synthetic set with actual Microsoft Word, Adobe and print-driver
exports. Add authored cell- and page-level references rather than treating an
extractor's agreement as truth. In PDFCraft, expose per-page decoding/coverage
diagnostics (skipped/unmapped glyphs, resource failures and clipping) and
make logical table order explicit. Then compare a candidate headless
projection with the current production path. Leave admission unchanged
until the corpus shows no silent omissions and produce a local review path
for cases that remain uncertain. Windows execution is not yet verified.
