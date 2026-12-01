# M5B.1 · Native PDF extraction feasibility

The [standalone probe](../../tools/m5b-native-pdf/Cargo.toml) extracts native text and geometry using PDFCraft. It implements the first feasibility task in the [M5A audit](M5A-pdf-audit.md). The production workspace keeps its existing dependencies and Rust 1.88 declaration. The probe has its own lockfile and Rust 1.95 minimum. The existing M4/C01E Windows package qualification remains open. [Windows checklist](C01E-validation.md)

## Reproduce

From the repository root, run these commands under WSL or in a Windows x64 MSVC developer shell with Rust 1.95.0. Use the same probe manifest and lockfile on both targets. The Windows build requires MSVC-compatible linking and Windows SDK and CRT libraries. The build used the fonts committed upstream and left `CRAFT_FONTS_DIR` and `CRAFT_FONTS_REQUIRED` unset.

```text
cd tools/m5b-native-pdf
python fixtures/generate.py
cargo +1.95.0 test --locked --release
cargo +1.95.0 run --locked --release -- fixtures/native.pdf
cargo +1.95.0 run --locked --release -- fixtures/rotated-crop.pdf
cargo +1.95.0 run --locked --release -- fixtures/mixed.pdf
cargo +1.95.0 run --locked --release -- --measure fixtures/native.pdf
```

The Python standard-library generator is optional when using the tracked fixture bytes. The mixed command returns exit code 2 with a JSON refusal on stderr and empty stdout. Add `--target x86_64-pc-windows-msvc` before `--` to select MSVC explicitly. For offline builds, provision the lockfile sources with `cargo fetch --locked` and add `--offline` to the build. If using a flattened `cargo vendor --locked` directory, place the pinned PDFCraft `Inter-Regular.ttf`, `Inter-SemiBold.ttf` and `DancingScript.ttf` in `assets/fonts` beside the vendor directory. The font crate uses source-relative `include_bytes!` paths that otherwise break when Cargo flattens the Git checkout. The executable itself reads a local file and needs no external model or Python runtime.

## Projection and coverage

The UTF-8 output map partitions the text into contiguous half-open byte ranges. Glyph spans carry zero-based page indices and four corners in crop-relative displayed page points, with the origin at top left and y increasing down. The quads represent upstream glyph em boxes. One glyph can map to several letters. A synthetic space, line, column or page break has its own span without a quad. A page break is attributed to the following page. PDF source offsets and editing anchors require a separate investigation.

The native fixture projects to the following text. Its drawing order interleaves the columns. The probe finds a full-height gutter and emits the left column first.

```text
Élodie d’Arc-Lévy
Montant 1 234,56 €

L’accord
Affiche créée

Deuxième page
```

The fragmented name reads as one name. The transformed and cropped fixture produces `À côté d’Évry\nCADRE`. The crop removes the leading `HORS ` from the second run. The first glyph quad starts at approximately `(60.0, 42.8)` and the test checks all four corners. The mixed fixture contains a native caption and a 25×7 raster spelling `SCAN`. It returns `{"reason":"image_content","page":0}` before producing any text.

Tests assert exact projection strings, UTF-8 boundaries and coverage of all output bytes, one quad for the multi-character `fi` ligature, explicit separator origins, page and column order, repeatability, rotation/crop geometry, typed mixed refusal and malformed and oversized input refusal. Warnings cover visible-text-only scope, inferred column order, crop and rotation.

The exploratory profile admits direct text operators, a flat page tree, one uncompressed page content stream per page and unembedded Helvetica Type 1 fonts with optional bounded uncompressed ToUnicode maps. Other structures can be refused, including forms, annotations, marked content, unsupported operators, inherited resources and images. Caps are 1 MiB input, 32 pages, 10,000 operators per page and 32 KiB per ToUnicode stream. Lopdf uses strict parsing and bounds a single eagerly decoded stream to 1 MiB. Those bounds do not certify total parser memory. PDFCraft exposes text truncation, which blocks success. Unmapped glyphs and other interpreter omissions can still go unreported by this interface. The gutter heuristic covers the tested layout and can misclassify more varied layouts. The probe establishes feasibility for synthetic PDFs. Production admission needs broader fixture coverage and explicit completeness and resource checks.

## Dependencies and MSRV

- PDFCraft `a3d4c3c38e909c13173439542df486e1eaa4816e` and Craft-libs `6afe03f5b6de3c288ddcd3dbf0bb0320a2b20ca8` are pinned. The probe uses `pdfcraft-render` and its patched `lopdf` for preflight, with Serde for JSON. This avoids the PDFCraft engine and application graphs. The facade still enables `craft-pdf/raster`, and includes COS, font shaping, Vello CPU, codecs, URL/ICU and parallel parsing dependencies. [Lockfile](../../tools/m5b-native-pdf/Cargo.lock) · [Graph, features and declared licenses](../../tools/m5b-native-pdf/dependency-graph.txt)
- The root patches pin the six Hayro family crates from Craft-libs and `lopdf`, `vello_cpu` and `vello_common` from PDFCraft's vendor tree. Leaving Vello on registry crates failed at `RenderContext::set_max_coverage` and `coverage_full`. The patched graph builds without the unrelated upstream UI and writer patches. The graph contains 161 unique package/version/source entries including the probe on WSL and 160 on Windows, counting normal/build edges and proc macros.
- Rust 1.95.0 (`59807616e`, LLVM 22.1.2) built the probe. Rust 1.94.1 refused the declared MSRV. With `--ignore-rust-version`, Rust 1.94.1 still failed compiling `pdfcraft-render` because `if let` match guards were unstable. This establishes Rust 1.95.0 as the minimum compatible stable release for this lock and facade.
- PDFCraft, Craft-libs, Hayro and Vello use MIT/Apache-2.0 terms and vendored lopdf uses MIT. Include upstream notices for embedded resources, including the BSD-3-Clause Foxit substitutes and Adobe CMaps, the CC0-1.0 ICC profile, and OFL-1.1 font assets where retained by the linker. The build needs no separately provisioned Craft Fonts checkout. The fixture raster and PDF contents come from the tracked generator. The graph and upstream attribution are inputs to the eventual redistribution inventory and SBOM. [PDFCraft attribution](https://github.com/storytold/pdfcraft/blob/a3d4c3c38e909c13173439542df486e1eaa4816e/ATTRIBUTION.md) · [Pinned vendor provenance](https://github.com/storytold/pdfcraft/blob/a3d4c3c38e909c13173439542df486e1eaa4816e/vendor/README.md)

## Platform results and measurements

The timer measures the first extraction in a fresh process, with and without local file read, and the median of 101 complete extractions with shared in-memory input. It checks each result against the first projection. Measurements include parsing and layout each time, with no attempt to evict the OS file cache. They exclude process startup and stdout formatting. These small fixtures establish order of magnitude and provide no large-document or integrated GLiNER memory result.

| Release build | Native results | Bytes | Cold extraction / with read | Warm extraction | Process peak |
| --- | --- | ---: | ---: | ---: | ---: |
| WSL 2 Linux x64, kernel 6.18.58.1 | 4/4 integration tests passed | 9,946,096 | 1.310 / 1.322 ms | 0.556 ms | 7,952 KiB RSS |
| Windows 11 x64 MSVC, build 26300 | 4/4 integration tests passed natively | 7,366,144 | 1.203 / 1.315 ms | 0.317 ms | 7,656 KiB observed peak working set |

Each platform median is from nine fresh process runs. Process memory is the largest peak across those runs, using GNU `time` under WSL and polling the OS peak working-set counter while the process was live on Windows. The final Windows peak could be higher than the last observed value. Executable sizes use Cargo's default release profile and exclude separate debug files. The Windows build used native `cargo.exe` and `rustc.exe`, Rust's MSVC-compatible LLD, Windows SDK 10.0.26100 and the 14.44 VC CRT build libraries. The two successful CLI projections matched byte for byte across platforms. Both mixed CLI runs returned exit code 2 with empty stdout. Fixture regeneration reproduced all three PDFs byte for byte.

ELF imports were libc, libm, libgcc_s and the glibc loader. Windows PE imports were `KERNEL32.dll`, `ntdll.dll`, `bcryptprimitives.dll`, `api-ms-win-core-synch-l1-2-0.dll`, `VCRUNTIME140.dll` and UCRT API sets `api-ms-win-crt-{runtime,stdio,math,locale,heap,string}-l1-1-0.dll`. The latter two groups inform standalone runtime provisioning. Clean-machine package behavior is outside this probe evidence.

## Direct Craft-libs comparison and M5B.2

An isolated comparison built the same Craft-libs pin with only the `interpret` feature, the applicable Hayro patches and Kurbo. A small interpreter device received raw Unicode, baseline origins and image callbacks. It correctly emitted `fi`, produced the rotated origin `(60, 40)`, and saw one image on the mixed page. It also read in drawing order with no reconstructed gaps and emitted the clipped-out `HORS ` text. It used 66 resolved WSL package/version/source entries including the smoke executable and produced an 8,168,880-byte WSL release executable. That comparison lacks preflight, layout, clipping, quads and JSON output, so its size is a directional result. The direct pin still declares Rust 1.95. Reimplementing the missing behavior would need dedicated layout, geometry and completeness tests.

For M5B.2, use the patched PDFCraft facade as the reference extraction backend. It already passes the projection and crop/rotation checks, and the direct smoke does not solve the toolchain constraint. Keep the dependency outside the production workspace until the toolchain decision and a broader profile pass. Add plaintext PDF fixtures with realistic French legal layout, explicit warnings for unmapped or hidden text, bounded support for common content compression and structured page resources, and tests for unambiguous reading order. Then connect the verified UTF-8 projection to the existing TXT review and prepared export path. Revisit direct Craft-libs only if measurement of the broadened profile shows the facade's dependency or memory cost is material.
