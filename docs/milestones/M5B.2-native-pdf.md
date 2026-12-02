# M5B.2 · Headless native PDF to TXT

## Dependencies and runtime

The production workspace pins Rust 1.95.0 and requires Rust 1.95. The service uses the M5B.1 `pdfcraft-render` and vendored `lopdf` pins and the same nine workspace patches. The original workspace versions of Serde and serde_json are retained. The renderer still enables the upstream CPU raster and font stack. Only its text interface is called. The lockfile resolves Git sources by commit and registry sources by checksum. The core stays independent of PDFCraft.

The pinned source manifests, attribution and notices identify PDFCraft, Craft-libs, Hayro and Vello as MIT OR Apache-2.0 and vendored lopdf as MIT. The build references Inter Regular and SemiBold and Dancing Script (OFL-1.1). The pinned Hayro resources include Foxit substitutes and Adobe CMaps (BSD-3-Clause) and the CGATS001Compat ICC profile (CC0-1.0). Distribution of a binary using this adapter requires the applicable upstream license texts, resource notices and transitive inventory. The standalone probe's MSVC imports were Windows system DLLs, VCRUNTIME140 and UCRT API sets. PDF extraction needs no separately installed PDF executable, font pack, Python or inference model. Clean-machine package verification and the final notice bundle belong to the distribution gate. [Pinned dependency and platform evidence](M5B.1-native-pdf-probe.md)
