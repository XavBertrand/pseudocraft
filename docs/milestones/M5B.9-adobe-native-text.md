# M5B.9: one verified image-free Adobe Distiller import

The original, unmodified [Apache PDFBox rotation fixture](https://github.com/apache/pdfbox/blob/71132aa40b3f792ac5666602500be79233a12eef/pdfbox/src/test/resources/input/rotation.pdf)
is produced by Acrobat Distiller 8.1.0, according to its metadata. It has two
native-text pages, a portrait page and a rotated landscape page, without
images, forms or annotations. The document is synthetic, but its producer
path is real. It now reaches the normal PseudoCraft document review. The
four visible lines, transcribed from the rendered pages and checked against
the upstream reference, match page by page (ignoring blank lines and
duplicated layout spaces). The external PDF is not copied into this repo.

## Admission changes

- Allow bounded, inert catalog fields: a local uncompressed XMP metadata
  stream, flat page labels, and enumerated page layout preferences. Never
  parse the XML or copy these data into the text projection or output PDF.
  Names/embedded files, unsafe action dictionaries, annotations and mixed
  raster pages remain outside the admitted profiles.
- Add a narrowly qualified non-embedded `TimesNewRomanPSMT` font alias;
  PDFCraft uses its fixed standard substitute. This path requires plain
  WinAnsi without encoding differences, embedded font programs or ToUnicode
  overrides. Codes are limited to printable ASCII and exact Times-Roman
  advance metrics. The parser and PDFCraft agree on the characters; rotated
  page geometry and render positions remain checked. Mark the substitution in
  the internal page evidence.
- Recognize bounded, uniform text scale and small spacing adjustments for
  that profile. Accept a single end-of-line after a complete flate page
  payload in that profile only; still refuse extra bytes or another payload.
  Neither producer metadata nor filename selects a profile.

## Verification and limits

The default Rust suite checks the passive catalog path, rejection of active
features and attachment trees, inconsistent font metrics and extra stream
bytes. Linux smoke checks also cover the original Adobe sample and an
unchanged Google Docs projection. Existing LibreOffice and mixed-image
regressions remain in the suite. To replay the unmodified Adobe fixture:

```sh
PSEUDOCRAFT_ADOBE_TEXT_FIXTURE=/path/to/rotation.pdf \
  cargo test --locked -p anonym-service --lib \
  adobe_distiller_sample_enters_the_normal_document_review -- --ignored
```

The ignored test pins the source bytes with SHA-256. It exercises inspection
and review, not just parsing. This qualifies one Adobe-produced document,
not Acrobat or PDFMaker exports in general. It does not qualify Adobe
tables, accented text on this font-alias path, CFF, OCR, or hybrid Word
indexes. The Windows ZIP remains to be tested.
