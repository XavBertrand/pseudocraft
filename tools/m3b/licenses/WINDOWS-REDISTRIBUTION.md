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
- A build with recordings also links the `symphonia` crates (MPL-2.0).
  `sources/` holds the exact source package of each, and `sources/SOURCES.txt`
  gives the address it can be downloaded from.
- Hayro's substitute Foxit fonts, Adobe CMaps and the public-domain ICC profile
  have separate upstream notices under the `hayro-interpret` and `hayro-cmap`
  entries; they are not covered by the license of PseudoCraft or the Rust crates.
- ONNX Runtime: see `../../assets/LICENSE` and
  `../../assets/ThirdPartyNotices.txt`. The latter contains Microsoft's
  source-code access information. For Eigen MPL-2.0, see the exact Windows
  build pin and verified public source link in WINDOWS-NATIVE-SOURCES.md.
- PDFium source notices and licenses are supplied under `../pdfium/`.
  VC++ runtime DLLs are not distributed. The worker's static CRT remains
  Microsoft code under the applicable REDIST terms. See
  `../Microsoft-CRT.txt`.
- The system Evergreen runtime is not bundled or installed by PseudoCraft.
  The MSVC build links the separate Microsoft WebView2 SDK static loader.
  Its original BSD-3-Clause license and third-party notice are in
  `native/webview2-sdk-1.0.3650.58/`.
  If SmartScreen is enabled, WebView2 uses Microsoft Defender SmartScreen
  and sends information to Microsoft as described in the
  [Microsoft Privacy Statement](https://aka.ms/privacy) and
  [Edge SmartScreen privacy documentation](https://learn.microsoft.com/en-us/microsoft-edge/privacy-whitepaper#smartscreen).
- The Setup uses [NSIS](https://nsis.sourceforge.io/License) (including the
  LZMA exception) and [Tauri's NSIS plugin](https://github.com/tauri-apps/nsis-tauri-utils).
  See also `NSIS-System-x86-MIT.txt` for System.dll's assembly source notice.
- Model weights are not enclosed. Their releases have separate licenses and
  notices; a build with names lists them in `MODELS.md`.

## Owner decision of 31 December 2026: static MSVC CRT, portable ZIP only

The project owner decided to publish the portable ZIP with the MSVC CRT
statically linked into the PDF process, built with Visual Studio Community
2026, and accepts the risk. This is the owner's decision: it is not a
confirmation by Microsoft, nor legal advice.

The owner confirmed that this decision covers both processes shipped in the
ZIP which link the CRT statically: the PDF process
(`pseudocraft-pdfium-worker.exe`) and the transcription process
(`pseudocraft-audio-worker.exe`).

The Setup is not published. Its status stays blocked, for this question and
for NSIS.

Read `windows-redistribution.json` for the release status. A candidate built
for an internal check is not an approval to distribute it.
