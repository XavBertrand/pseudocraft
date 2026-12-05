# PseudoCraft Windows third-party redistribution notices

This is a third-party notice collection, not a license grant for PseudoCraft's
own code. Each work retains its own terms. Read the notices and warranty
disclaimers supplied with the respective component. No endorsement is implied.

- `index.json` records Rust and npm components selected for this distribution.
  The original notices sit under `rust/` and `npm/`; consult the listed
  sources for a component whose distribution did not include a separate notice.
- `sources/SOURCES.txt` identifies and explains how to open the unmodified,
  checksum-verified source archive for the MPL-2.0 crate option-ext 0.2.0.
  Copying, modifying and redistributing those sources remains subject to MPL-2.0.
- Hayro's substitute Foxit fonts, Adobe CMaps and the public-domain ICC profile
  have separate upstream notices under the `hayro-interpret` and `hayro-cmap`
  entries; they are not covered by the license of PseudoCraft or the Rust crates.
- ONNX Runtime: see `../../assets/LICENSE` and
  `../../assets/ThirdPartyNotices.txt`. The latter contains Microsoft's
  source-code access information. For Eigen MPL-2.0, see the exact Windows
  build pin and verified public source link in WINDOWS-NATIVE-SOURCES.md.
- PDFium source notices and licenses are supplied under `../pdfium/`.
  The Visual C++ app-local DLLs are Microsoft's redistributable code, under
  [Visual Studio redistribution terms](https://learn.microsoft.com/en-us/visualstudio/releases/2022/redistribution),
  and remain separately licensed. See `../Microsoft-CRT.txt`.
- The Setup, not the portable ZIP, bundles Microsoft's original WebView2
  Evergreen Standalone Installer under separate Microsoft terms. See
  [Microsoft's distribution documentation](https://learn.microsoft.com/en-us/microsoft-edge/webview2/concepts/distribution#offline-deployment).
- The Setup uses [NSIS](https://nsis.sourceforge.io/License) (including the
  LZMA exception) and [Tauri's NSIS plugin](https://github.com/tauri-apps/nsis-tauri-utils).
  These are distinct from the installed application.
- Model weights are not enclosed. Their releases have separate licenses and notices.

Read `windows-redistribution.json` for the release status. A candidate built
for an internal check is not an approval to distribute it.
