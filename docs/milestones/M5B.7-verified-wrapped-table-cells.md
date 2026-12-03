# M5B.7: wrapped cells in a verified native PDF table

The existing synthetic `writer-docx.pdf` is an export from LibreOffice after
a DOCX round-trip. Its two pages now enter the normal PDF review path and
match the same authored reference as `writer.pdf`, including
`1 | Affiche créée | 250 €`. This is not a new LibreOffice-specific profile.

The verifier still requires agreement on every non-space glyph between the
source operators and PDFCraft. It uses source order to group the already
verified runs into cells and cross-checks the proposed grid: aligned column
anchors, non-overlapping rows, bounded line spacing, a common horizontal band
per row, and no cell invading its neighbor. It only admits complete rows with
at least three columns and at most four lines per cell. It inserts a space for
a supported ordinary word wrap, retains the glyphs' original page coordinates,
and flags the page in review so the user can check the inferred spaces.
Apparent identifiers split across a wrap, incomplete rows, overlaps and
competing orders are still refused. This is not support for merged cells,
bidirectional text, or arbitrary wrapped identifiers.

## Validation

- Authored text and four tab boundaries match for both Writer fixtures.
  The two pieces of the wrapped cell still point to different physical lines.
- Geometry/refusal tests cover reordered columns, missing cells, overlap and
  identifier-like breaks. An eight-page Google Docs synthetic sample has the
  same full projection as M5B.6, including geometry and warnings.
- The frontend test verifies the page-specific review warning. The native
  Tauri review test was added to the suite and still needs a Windows run,
  along with manual qualification of the portable ZIP.

## Real producer smoke checks (not qualified)

The files below were inspected and run through production admission locally.
No external sample is copied into this repository. These are provenance-
identified smoke checks, not a representative corpus or authored references.

Public source: [Adobe PDF Services SDK samples, pinned revision](https://github.com/adobe/pdfservices-node-sdk-samples/tree/8f1889564d3d35e566861f8eb3c9128665b1a07c/resources).

| Sample | Producer (PDF metadata) | Current result |
| --- | --- | --- |
| `watermark.pdf` | Microsoft Word for Microsoft 365 | Refused by the structural gate; the trailer uses both `/Prev` and `/XRefStm`. |
| `pdfPropertiesInput.pdf` | Adobe PDF Library 20.13.106 / Acrobat PDFMaker for Word | Refused by the cross-reference span limit; the linearized file's final `startxref` points near the front. |
| `autotagPDFInput.pdf` | Adobe PDF Library 21.1.174 / Acrobat PDFMaker for Word | Same structural limit on a linearized file. |
| `sampleInvoice.pdf` | Adobe HTML2PDF | Same structural limit on a linearized file. |

The most useful next investigation is bounded cross-reference traversal for
linearized and hybrid/incremental PDFs, with tests for completeness and
consistency before broadening font or table support. A bigger byte limit alone
does not validate the chain.
