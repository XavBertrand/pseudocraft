# M5B.6: independently verified simple TrueType PDF imports

The production import path now accepts the synthetic `writer.pdf` from the
existing LibreOffice corpus. Its two pages match an authored projection
based on the original HTML, including the cell boundaries, accents,
ligatures and amounts. No producer name, version or whole-PDF digest is used.

## Admission

- Keep bounded PDF structure and the existing PDFCraft glyph/position
  reconciliation. Permit only the passive `XYZ` initial viewport form,
  pointing at a page of this PDF. Action dictionaries remain refused.
- For a simple symbolic TrueType subset with a single Macintosh format-0
  byte-to-glyph map, do not trust its `ToUnicode` claims alone. Verify the
  unhinted outline and advance of every mapped glyph against fingerprints
  from independently sourced fonts. Require the built-in reference
  program-table signature, reject unsupported font table classes, and
  verify the PDF advance width against the embedded font width.
- The initial fingerprint reference set is DejaVu Sans regular and bold
  2.37, using the two SHA-256-pinned files in the generator test. These
  hashes are of reference outline operations, not user PDFs or producer
  names. Ambiguous symbols are refused except the ASCII hyphen, whose
  outline may match the typographic hyphens; claims of the typographic
  variants are not admitted through this path.
- Reconcile source text runs with PDFCraft's rendered glyph positions and
  reading order. Enable simple lines and aligned single-line table cells.
  The Writer DOCX round-trip remains refused: its uneven, wrapped table
  cannot be verified by this layout path. Scanned/mixed pages, action
  dictionaries, and unsupported or inconsistent text are still refused.

This is one format-independent capability, not support for every LibreOffice
or Word export. It does not replace the strict PDF gate. It adds no OCR,
network access or alternate production renderer.

## Validation

- The service tests cover exact authored text and four cell separators,
  unknown producer metadata, a tampered Unicode claim, an active opening
  action, and refusal of the ambiguous wrapped-cell fixture.
- The locally supplied Google Docs synthetic sample is compared before
  and after using its complete projection (text, geometry and warnings).
  The source sample is not in this branch.
- Native Windows ZIP and installed-app qualification remain open.

To regenerate the reference data, use the ignored generator in
`pdf::preflight::shape_font` with `DEJAVU_REGULAR` and `DEJAVU_BOLD` set.
It rejects nonmatching source hashes. Each block contains a program-table
digest followed by sorted scalar/outline-advance digests. The bundled
DejaVu notices also cover the reference family.
