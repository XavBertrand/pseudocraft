# PseudoCraft M1 implementation checklist

Execute in order. The Python reference stays read-only.

- [x] M1.1 Create the Cargo workspace with a headless default member, initialize Tauri and the frontend, and verify basic compilation with locked dependencies.
- [x] M1.2 Implement typed Rust contracts and the in-memory mock. Verify the three fixtures, exact longest boundary-aware restoration, Unicode, whitespace, session isolation, creation and deletion with headless tests.
- [x] M1.3 Wire typed native commands and explicit browser preview. Share synthetic fixtures and verify wire shapes, mock isolation, scoped native file selection and fail-closed backend selection.
- [x] M1.4 Match the reference layout. Exercise file selection/drop, unsupported input, progress, deletion confirmation, active dictionary, debounced restoration, and factual clipboard feedback.
- [x] M1.5 Run Rust formatting, Clippy and tests, and npm clean install, tests and build. Inspect the browser at 1280 × 720 where available. Verify mock safety and document limitations.
- [x] M1.6 Configure the native Windows release workflow, manual dispatch, demonstration executable upload, and optional offline NSIS installer. Document setup and manual acceptance.
- [x] Build the native Windows x64 release in GitHub Actions and download the demonstration artifact.
- [x] Launch the downloaded demonstration on the developer’s Windows 11 machine and approve the native UI visually.
- [ ] Record the CI run URL and per-step test results with the acceptance evidence.
- [ ] Record results for the remaining individual checks in [Manual UI acceptance](#manual-ui-acceptance).

## Verification evidence

**M1 startup and visual acceptance complete. Individual Windows checks below remain open until confirmed.**

| Check | Result |
| --- | --- |
| `cargo fmt --all -- --check` and `cargo clippy -p anonym-core --all-targets -- -D warnings` | Passed. |
| `cargo test -p anonym-core` | Passed three headless tests including the six shared restoration cases. |
| `npm ci`, `npm run test`, `npm run build` | Passed with the locked npm dependencies. Vitest passed 18 tests. Vite built the bundled frontend without the browser mock dictionary. |
| Browser smoke | Playwright Chromium on WSL at 1280 × 720. Inspected the single-window layout and restoration highlights against the reference, checked synthetic file drop, progress, keyboard deletion, session switching and actual clipboard text. No horizontal overflow at 1280, 640 or 480 px. |
| `cargo test --workspace --locked` on WSL | Native WSL build was blocked by missing Linux desktop development libraries, including GTK dependencies and JavaScriptCoreGTK 4.1. The Windows workflow runs the workspace tests on MSVC. |
| Windows-target compile-only check | `cargo check --locked -p anonymapp --target x86_64-pc-windows-msvc` passed from WSL with an LLVM resource compiler extracted to `/tmp`. Also passed with `--features tauri/custom-protocol` to check the embedded frontend path. The WSL compile-only check ended before linking. The native Windows run is recorded separately below. |
| Windows release workflow | The developer confirmed that the native GitHub Actions release succeeded after the Tauri compatibility fix and that `PseudoCraft-DEMONSTRATION.exe` was downloaded. Per-step CI test logs and the optional NSIS result were outside the reported evidence. |
| Native Windows smoke | The developer confirmed successful startup of the downloaded executable on Windows 11 and visually approved the running UI. This confirms startup and initial WebView rendering. Individual interaction checks and the WebView2 runtime version are tracked separately. |

The Windows checkout would reject the tracked `image.png:Zone.Identifier` metadata sidecar because its filename contains a colon. The sidecar was removed from version control. The reference PNG is unchanged. The Python reference received no changes.

## Working Windows build configuration

The [PseudoCraft Windows demonstration workflow](https://github.com/XavBertrand/pseudocraft/blob/04a9f180c3d0b7ffab8f77d5c833211015ca47ce/.github/workflows/windows.yml) runs on `windows-2022` with Node.js 24 and the stable `x86_64-pc-windows-msvc` Rust toolchain. It supports push, pull request and manual dispatch. It uses `npm ci`, runs `npm run check:tauri` before compilation, and runs the frontend tests. The command `npm run tauri -- build --target x86_64-pc-windows-msvc --no-bundle --ci -- --locked` builds and embeds the production frontend and links the native release. The workflow schedules `cargo test --workspace --locked --target x86_64-pc-windows-msvc` before staging and uploading `PseudoCraft-DEMONSTRATION.exe` as **PseudoCraft-Windows-x64-DEMONSTRATION**. Manual dispatch can also request an NSIS installer with offline WebView2 setup.

The Rust `tauri` crate is pinned to **2.11.6** and `@tauri-apps/api` to **2.11.1**. Their major and minor versions must match. The independently versioned CLI remains **2.13.0**. The build helper is **2.6.3**, the direct Rust plugins are `tauri-plugin-dialog` **2.7.3** and `tauri-plugin-opener` **2.5.5**, and the resolved transitive `tauri-plugin-fs` is **2.5.2**. The [compatibility preflight](../../apps/desktop/scripts/check-tauri-versions.mjs) and Tauri’s own build-time check both remain enabled. Keep the exact direct dependency constraints and commit any deliberate lockfile changes together. [Cargo lockfile](../../Cargo.lock) · [npm lockfile](../../apps/desktop/package-lock.json)

## Visual and mock decisions

The workspace follows the reference's light gray sidebar, dashed file drop area, green result card, paired text panels and blue copy action. It adds the required demo warning, active dictionary label, file dates and counts, and keyboard-accessible deletion. Native Windows supplies the window frame. The browser preview leaves it to the browser. The restored panel starts empty until the user pastes text or selects **Tester un exemple**.

The three initial sessions use individual synthetic dictionaries. New sessions clone the template for the selected format and keep only the input leaf name in memory. Mock counts are illustrative. Artifact names and content explicitly identify the demonstration, and all synthetic artifacts are TXT regardless of the selected input extension. No source file is opened. The browser reports folder reveal and file clipboard as unavailable. On Windows the copy action is intended to use the actual synthetic file through `CF_HDROP`. Mock artifacts live in an app-owned temporary directory for the running application. Session state resets when the app closes.

## Manual UI acceptance

Use the [GitHub Actions download procedure](https://github.com/XavBertrand/pseudocraft/blob/04a9f180c3d0b7ffab8f77d5c833211015ca47ce/docs/development.md#obtain-the-m1-windows-demonstration-build) and record the run URL, commit, Windows build and WebView2 version. Use a standard Windows account and synthetic content.

- [x] Launch the downloaded `PseudoCraft-DEMONSTRATION.exe` on Windows 11 and visually review the rendered native UI. Confirmed by the developer.
- [ ] Check the **PseudoCraft** title bar and sidebar text and the exact **Mode démonstration — aucune anonymisation réelle** warning as individual assertions.
- [ ] Open the native file picker, cancel it once, then select a synthetic TXT file. Confirm a mock session and a demonstration result appear. Confirm the input file remains unchanged.
- [ ] Drop a second synthetic supported file from Explorer into the app. Confirm the new mock session becomes active. Confirm a PDF or a multi-file drop reports a controlled error.
- [ ] Select **Ouvrir le dossier** and confirm Explorer shows the synthetic TXT output. Select **Copier le fichier**, then paste into a separate Explorer folder while the app is open. Open the pasted file to confirm it is an actual TXT containing only demonstration content.
- [ ] Paste the synthetic example in the response field. Confirm live restoration, highlights and occurrence counts. Switch sessions with text present and check that the copy action waits for the new result.
- [ ] Select **Copier le résultat** and paste into Notepad. Confirm the clipboard contains the restored plain text with the expected whitespace and line breaks.
- [ ] Close the app, stop any WSL Vite preview, disconnect networking, and relaunch with WebView2 installed. Confirm startup, rendering and a synthetic restoration with no Vite server. Record any failed prerequisite.
- [ ] If testing the optional installer, run it with networking disconnected, then launch PseudoCraft from the Start menu and repeat the checks. Record installer results separately.
