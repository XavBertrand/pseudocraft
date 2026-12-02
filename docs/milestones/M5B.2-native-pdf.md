# M5B.2 · Headless native PDF to TXT

## Dependencies and runtime

The production workspace pins Rust 1.95.0 and requires Rust 1.95. The service uses the M5B.1 `pdfcraft-render` and vendored `lopdf` pins and the same nine workspace patches. The original workspace versions of Serde and serde_json are retained. The renderer still enables the upstream CPU raster and font stack. Only its text interface is called. The lockfile resolves Git sources by commit and registry sources by checksum. The core stays independent of PDFCraft.

The pinned source manifests, attribution and notices identify PDFCraft, Craft-libs, Hayro and Vello as MIT OR Apache-2.0 and vendored lopdf as MIT. The build references Inter Regular and SemiBold and Dancing Script (OFL-1.1). The pinned Hayro resources include Foxit substitutes and Adobe CMaps (BSD-3-Clause) and the CGATS001Compat ICC profile (CC0-1.0). Distribution of a binary using this adapter requires the applicable upstream license texts, resource notices and transitive inventory. The standalone probe's MSVC imports were Windows system DLLs, VCRUNTIME140 and UCRT API sets. PDF extraction needs no separately installed PDF executable, font pack, Python or inference model. Clean-machine package verification and the final notice bundle belong to the distribution gate. [Pinned dependency and platform evidence](M5B.1-native-pdf-probe.md)

## Native extraction profile

The headless service admits a single classic cross-reference table, a flat page tree with basic inheritance, and direct text from Helvetica Type 1 with validated WinAnsi mappings (including the tested `fi` difference). Page streams can be raw or a single zlib-wrapped FlateDecode stream. The adapter directly uses the already locked flate2 to require a complete stream and checksum. The parser checks text operators and independently accounts for the non-space glyphs before comparing them with PDFCraft's output. Unsupported operators, image resources, encryption, clipping of text, unreliable glyph maps and malformed inputs yield typed refusals.

Projection spans partition UTF-8 bytes and identify the zero-based page and the glyph quad in displayed crop-relative points. Layout uses LF for lines, two LF for page and inferred two-column boundaries, and tabs for large same-row gaps, including the supported text-only table layout. Crop, rotation and inferred layout are surfaced as warnings. Whitespace is reconstructed. The output covers admitted page text and omits document metadata. Complex layouts, scans and mixed pages, annotations, forms, outline text, embedded fonts, incremental PDFs and cross-reference or object streams are outside this profile.

Independent ceilings are 1 MiB source, 32 pages, 512 cross-reference entries, 512 KiB cumulative decoded resources, 128 KiB per content stream, 16 KiB per Unicode map, 12,000 text operators, 8,000 shown glyphs per page, 64,000 glyphs per document and 128 KiB projected UTF-8. These are size and work bounds for admission and extraction. They do not establish a formal bound on third-party parser memory or qualify arbitrary PDF layouts.

## Headless review and publication

Call `Store::txt_inspection` at the expected case revision, then `TxtInspection::inspect_pdf` with the local source and production inference engine. The returned `PdfDraft` exposes the UTF-8 projection, detection report and extraction evidence. `prepare_pdf_review` and `resolve_pdf_review` use the existing M4E/M4F review plan. The service rechecks the case revision, PDF identity, source SHA-256 and projection SHA-256 at review and preview. `export_pdf_txt` uses the existing TXT staging, integrity verification and no-clobber publication path. It holds the verified source while publishing on Windows and rejects destinations that alias the original. Only the pseudonymized artifact is staged.

The sealed document history records the source PDF SHA-256 and the projection SHA-256 for new PDF operations. Existing TXT records remain readable. Restoration uses the dictionary of the artifact’s producing revision and returns the exact extracted UTF-8 text. Cross-format cases and history use the same dictionary and alias resolution. The integration tests cover TXT then PDF, PDF then TXT, stable person and alias keys, both affirmative and keep review decisions, stale revisions, changed source bytes, refusal, hard-link protection, case isolation and restoration after database reopen.

## Validation

- **WSL 2 x64** · The dependency-only locked build passed 73 existing core and service tests. The integrated locked test run with `anonym-core/native` passed 90 tests, including the M4E baselines, M4F core path with the pinned model and ONNX Runtime 1.24.3, publication recovery with the service test protector, and both production PDF suites. Vitest passed 35 tests in the existing desktop suite.
- **Windows 11 x64 build 26300** · The corresponding 90 locked Rust tests ran as MSVC-target binaries on Windows, including native DPAPI publication, recovery and restoration. Rust 1.95.0 and LLD used the Windows SDK and Microsoft CRT import libraries. The test build cross-compiled from WSL with MinGW-built C objects for the bundled SQLite and Oniguruma dependencies. This exercises the MSVC Rust target and Windows runtime on the development host. All 10 experimental desktop Rust tests passed natively, including the M4F pinned A/B review, the pinned-model durable export, and the offline cache reuse test.
- **Integrity** · The M4E baselines verified all four pinned SHA-256 values on both platforms. Those fixture files are byte-identical to `5a25617`. The existing M2B fixture checksum list also passed. The root lock grew from 581 to 657 package entries with zero existing entries removed. All Git pins and the package checksums remain recorded in the lock.

### Extraction repeatability and memory

The three SHA-256 values below cover the entire serialized projection, including text, byte ranges, quads and warnings. Windows and WSL produced identical values on the synthetic fixtures.

| Projection | SHA-256 |
| --- | --- |
| Compressed legal pages | `cb48a695c84c5eb63995874adedb925af500349fb99bbf179960b7f089e7b63a` |
| Two-column native probe fixture | `46ff7c8a51ed5770dc2079eaf828d6ffe73896730e5933ce0e8f5adb650f4195` |
| Rotated and cropped page | `68f3b50e1eab8f2c3f69b9ac3efcf4ab7023655c0cc24ea178e50a82ec759069` |

Five fresh release test processes per platform extracted the three fixtures in the order shown. WSL `time -v` reported a maximum RSS of 8,732 KiB. Windows reported a highest sampled working set of 8,232 KiB. The Windows measurement used a small test harness with byte-identical production adapter code and the same locked extraction dependencies. These process measurements include the test harness and exclude GLiNER and the database workflow. Windows sampling may miss a short-lived maximum. The production extraction PE test imported Windows system DLLs, VCRUNTIME140 and UCRT API sets. The service test also used the installed Windows components for DPAPI and file integrity. The PDF path introduced no separate runtime DLL.

## Remaining qualification

The supported input profile is deliberately narrow. Many PDFs generated by office and legal tools use embedded fonts, object streams, complex layout, or raster content. They require separate extraction coverage. Page reading order is inferred from geometry, and the synthetic fixtures cover a small set of layouts. The third-party parser still needs broader hostile-input and large-document testing. PDF release qualification, the complete redistribution notice inventory and exact Windows package testing remain open. PII detection can still miss content in technically successful projections.

The dependency and extraction commits are `68ea101` and `660c252`. This report is included in the headless integration commit.
