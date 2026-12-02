# M5B.3 · Native PDF compatibility and desktop review

The experimental Windows workspace accepts a local TXT or PDF through the picker or a native file drop. For PDFs, review uses the existing M4F decisions and shows page numbers alongside excerpts. Preview identifies the loss of PDF layout. The destination picker opens in the source directory with the proposed filename `<stem>.anon.txt`. Publication and recovery use the existing protected case store. The extracted original stays in memory. Historical restoration uses the producing revision and returns the exact UTF-8 projection.

## Qualified coverage

- **Native glyphs.** The Type0 profile admits horizontal `Identity-H` with an embedded TrueType `CIDFontType2` subset. The adapter verifies every shown code against ToUnicode, CID-to-glyph mapping and the font's independent Unicode cmap. It accounts for every non-space glyph and compares that count by Unicode surface with the renderer's output. Verified ligatures may map to a multi-letter Unicode sequence. Font streams and maps use strict bounded decoding.
- **Compressed structures.** The adapter verifies a single cross-reference stream and its active object-stream directories before passing the file to lopdf and PDFCraft. The accepted formats are raw or one zlib stream, with the tested PNG Up predictor for cross-reference rows. Object counts, compressed membership, stream and aggregate decoded sizes are bounded. The M5B.2 classic cross-reference profile remains supported.
- **Page text.** The supported viewport clip is rectangular and every projected glyph quad must fit the declared viewport. The accepted graphics state is opaque with normal blending. Reading order covers the verified columns and repeated aligned table rows with headers and footers. Geometry-based layout remains heuristic.
- **Producer evidence.** The untagged Windows Edge/Skia print of the synthetic two-page contract passes, including French names, accented headers and footers, and the fee table. The qpdf object-stream variant projects identically to its classic source. The generated TrueType fixture verifies a non-identity CID-to-glyph map and a decomposed `fi` ligature. [Fixture provenance and notices](../../crates/anonym-service/tests/fixtures/producers/README.md)

The default tagged Edge print and the actual LibreOffice Writer and DOCX round-trip exports in the fixture set are refused. The tested Writer fonts use remapped simple TrueType subsets with no independent Unicode cmap. Their alternate mapping is insufficient for this profile. We have no producer acceptance evidence for Microsoft Word's PDF exporter or the Microsoft Print to PDF driver. Scans, mixed image and text pages, encryption, unreliable maps, alternate tagged text, unsupported drawing operators, incremental and hybrid cross-reference chains and malformed files remain outside the admitted profile. Resource-limit failures have distinct codes. PII detection can still miss content in technically successful projections.

The only newly direct Cargo edges are to the already pinned `hayro-syntax` and `skrifa` versions. The lock keeps the same package set and introduces no new PDF runtime DLL.

## Validation

- WSL passed 86 regular core, service and PDF regression tests and all four pinned ONNX tests. The standalone projection comparison ran the opt-in measurement test and produced the same serialized text, geometry and warnings as Windows for all six entries.
- Windows 11 x64 passed 94 core, service and PDF tests and 13 desktop Rust tests. The x64 MSVC Rust binaries ran natively with Windows DPAPI. The build used Rust 1.95.0 and LLD with the Windows SDK and CRT libraries and cross-compiled C objects for bundled SQLite and Oniguruma. The native regression covers PDF review, exact restoration after reopening, cross-format alias reuse, occupied destinations, changed sources, stale operations and interrupted PDF publication.
- The frontend passed 37 Vitest tests and the production TypeScript/Vite build. The PDF drop test checks page labels, layout-loss messaging, mandatory review and the proposed filename. The refusal test checks French and English explanations. All four frozen M4E fixture hashes remain unchanged.
- An isolated WebView2 development build used the native picker and pinned GLiNER to review and export the two-page PDF and related TXT. Each import required an explicit choice. The exports reused the same alias, the source hashes stayed unchanged, and the reopened case restored both texts exactly after process restart. The native drop event is covered by the frontend integration test.

| Projection | SHA-256 of serialized projection |
| --- | --- |
| Compressed legal and equivalent qpdf object streams | `cb48a695c84c5eb63995874adedb925af500349fb99bbf179960b7f089e7b63a` |
| Two-column native | `46ff7c8a51ed5770dc2079eaf828d6ffe73896730e5933ce0e8f5adb650f4195` |
| Rotated crop | `68f3b50e1eab8f2c3f69b9ac3efcf4ab7023655c0cc24ea178e50a82ec759069` |
| Windows Edge contract | `5b3d0eb9cc29c7a5b71f64b8773c7e3daa88d5b68867847f04578652214415ec` |
| Embedded subset ligature | `40f1c3728d04c9c518f153496280eb97ff139eb66455251f37abe788508a0047` |

Exact Windows portable and Setup qualification remains open. Required evidence includes the redistributed dependency and font notices, the exact built artifacts and their hashes, clean standard-user offline runs with verified runtime/model assets, WebView2 availability, second-account DPAPI denial and the interrupted publication matrix on those artifacts. The current development-host results do not close M4/C01E or qualify a PDF release.

The extraction commit is `b45d6cd`. The desktop integration commit includes this report.
