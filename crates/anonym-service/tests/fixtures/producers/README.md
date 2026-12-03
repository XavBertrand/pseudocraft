# Synthetic producer fixtures

All names, contacts and legal text were written for this test corpus. The source contract has a summary, signatories, two pages, a fee table and French accents. DejaVu Sans is shared by the fixture generators and its notice is included here.

| Fixture | Provenance | Expected admission |
| --- | --- | --- |
| `edge-untagged.pdf` | Windows 11 Edge 158 headless print, Skia/PDF m158. Input `contrat-print.html`. Use `--headless --no-pdf-header-footer --disable-pdf-tagging --print-to-pdf=...`. The input disables CSS ligatures. | Accepted with CID TrueType subsets, a horizontal identity encoding, viewport clipping and ranged ToUnicode entries. |
| `edge.pdf` | Same Windows Edge print with default tagging and ligatures, using `contrat.html`. | Refused for document structure tags and marked content with alternate text. |
| `writer.pdf` | LibreOffice 24.2.7.2 Writer/Web with `contrat.html` and `pdf:writer_web_pdf_Export:{"UseTaggedPDF":{"type":"boolean","value":"false"}}`. | Accepted by the M5B.6 bounded simple TrueType profile. The passive initial viewport is inert; the MacRoman byte-to-glyph map and Unicode claims are checked against known outline fingerprints. |
| `writer-docx.pdf` | LibreOffice first converted `contrat.html` with `docx:Office Open XML Text`, reopened that synthetic DOCX and used `pdf:writer_pdf_Export` with tagging disabled. | Accepted by the M5B.7 bounded wrapped-cell layout verifier, with a page-specific review warning. This is a DOCX round-trip, with LibreOffice as the PDF producer. |
| `objects.pdf` | qpdf 11.9.0 with `--deterministic-id --object-streams=generate` on the existing `../legal.pdf`. | Accepted. The projection matches the original fixture byte for byte, including geometry. |
| `subset.pdf` | `subset.py`, FontTools 4.46.0 and DejaVu Sans 2.37, using a distinct two-byte CID and glyph ID. | Accepted with a counted, independently verified `fi` ligature. |

The producer PDFs are captured bytes. Timestamps and tool versions can change the exported PDF bytes. Microsoft Word and the Microsoft Print to PDF driver were outside these producer captures.
