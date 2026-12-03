# M5B.8: bounded cross-references for linearized PDFs

The import service can now read the two-section, non-incremental form of a
linearized PDF, with either classic tables or cross-reference streams. It
bounds each actual index section instead of measuring the distance from the
first-page index to the end of the document. The strict text and content
profile is unchanged.

The verifier uses the pinned PDFCraft stack (Hayro PDF syntax and lopdf).
It checks the linearization declaration, both index ranges, their forward
link, self-entries, direct object headers and compressed-object membership.
The two ranges must be disjoint; malformed, cyclic or inconsistent indexes
do not reach the text review. A bounded, acyclic object-stream `Extends`
relation is validated but never used to resolve object contents. The effective
xref entries, root and first page must agree with the loader. This does not
admit hybrid indexes or general incremental revisions. It does not interpret
hint tables, run actions, or loosen image, font or page-content validation.

## Validation

- Two synthetic fixtures derived from `legal.pdf` through pikepdf/QPDF
  (classic table and stream) import with the **same complete projection** as
  the original, including text, cell separators and geometry. The stream
  fixture is also exercised through the normal document review service.
- Negative cases include inconsistent or cyclic offsets, stale length,
  contradictory page count, overlapping sections and duplicate trailer keys.

## Public producer samples

Replay with the original samples from the
[Adobe PDF Services examples, pinned revision](https://github.com/adobe/pdfservices-node-sdk-samples/tree/8f1889564d3d35e566861f8eb3c9128665b1a07c/resources).
Do not add them to the application or test fixtures. The ignored Linux test
`local_linearized_pdf_stages` checks the structure and import separately
when `PSEUDOCRAFT_ADOBE_FIXTURES` points to those resources.

| Sample | Verified index | Complete import |
| --- | --- | --- |
| `pdfPropertiesInput.pdf` | Yes, 355 objects | Refused by the catalog/content profile; also includes images. |
| `autotagPDFInput.pdf` | Yes, 157 objects | Refused by the catalog/content profile; also includes images. |
| `sampleInvoice.pdf` | Yes, 707 objects | Refused by the catalog/content profile; also includes images. |
| `watermark.pdf` (Word) | Outside scope: hybrid/incremental | Refused. |

No real Adobe sample passed full import. The two positive synthetic cases
establish that the linearized packaging alone no longer blocks supported
text. Next, qualify passive catalog fields on an image-free sample without
relaxing the visible-text checks. The Windows ZIP remains to be tested.
