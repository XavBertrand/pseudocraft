# M1 implementation checklist

Execute in order. The Python reference stays read-only.

- [x] M1.1 Create the Cargo workspace with a headless default member, initialize Tauri and the frontend, and verify basic compilation with locked dependencies.
- [x] M1.2 Implement typed Rust contracts and the in-memory mock. Verify the three fixtures, exact longest boundary-aware restoration, Unicode, whitespace, session isolation, creation and deletion with headless tests.
- [x] M1.3 Wire typed native commands and explicit browser preview. Share synthetic fixtures and verify wire shapes, mock isolation, scoped native file selection and fail-closed backend selection.
- [x] M1.4 Match the reference layout. Exercise file selection/drop, unsupported input, progress, deletion confirmation, active dictionary, debounced restoration, and factual clipboard feedback.
- [x] M1.5 Run Rust formatting, Clippy and tests, and npm clean install, tests and build. Inspect the browser at 1280 × 720 where available. Verify mock safety and document limitations.
- [x] M1.6 Add Windows CI and reproducible Windows commands. Attempt native validation where supported. Implementation completion requires core and frontend checks and an interactive mock UI. Full acceptance additionally requires a running native Windows smoke test.

## Verification evidence

**Implementation complete. Native Windows acceptance pending.**

| Check | Result |
| --- | --- |
| `cargo fmt --all -- --check` and `cargo clippy -p anonym-core --all-targets -- -D warnings` | Passed. |
| `cargo test -p anonym-core` | Passed three headless tests including the six shared restoration cases. |
| `npm ci`, `npm run test`, `npm run build` | Passed with the locked npm dependencies. Vitest passed 18 tests. Vite built the bundled frontend without the browser mock dictionary. |
| Browser smoke | Playwright Chromium on WSL at 1280 × 720. Inspected the single-window layout and restoration highlights against the reference, checked synthetic file drop, progress, keyboard deletion, session switching and actual clipboard text. No horizontal overflow at 1280, 640 or 480 px. |
| `cargo test --workspace --locked` on WSL | Native build blocked by missing D-Bus development files. GTK 3 and WebKitGTK 4.1 were also absent. |
| Windows-target compile-only check | `cargo check --locked -p anonymapp --target x86_64-pc-windows-msvc` passed from WSL with an LLVM resource compiler extracted to `/tmp`. Also passed with `--features tauri/custom-protocol` to check the embedded frontend path. No Windows executable was linked or run. |
| Native Windows smoke | Interop check did not find Cargo, Rustup, Node.js or `cl` on Windows PATH. Windows CI configuration was added. Native WebView2, file picker and drop, Explorer, actual file clipboard and offline launch await Windows validation. |

The Windows checkout would reject the tracked `image.png:Zone.Identifier` metadata sidecar because its filename contains a colon. The sidecar was removed from version control. The reference PNG is unchanged. The Python reference received no changes.

## Visual and mock decisions

The workspace follows the reference's light gray sidebar, dashed file drop area, green result card, paired text panels and blue copy action. It adds the required demo warning, active dictionary label, file dates and counts, and keyboard-accessible deletion. Native Windows supplies the window frame. The browser preview leaves it to the browser. The restored panel starts empty until the user pastes text or selects **Tester un exemple**.

The three initial sessions use individual synthetic dictionaries. New sessions clone the template for the selected format and keep only the input leaf name in memory. Mock counts are illustrative. Artifact names and content explicitly identify the demonstration, and all synthetic artifacts are TXT regardless of the selected input extension. No source file is opened. The browser reports folder reveal and file clipboard as unavailable. On Windows the copy action is intended to use the actual synthetic file through `CF_HDROP`. Mock artifacts live in an app-owned temporary directory for the running application. Session state resets when the app closes.

## Manual UI acceptance

- Launch the native dev build, then launch the bundled mock with the network disconnected. Confirm one decorated window and a visible demonstration warning.
- Select a synthetic file with the chooser and cancel a second selection. Test dropping one supported file and rejecting a PDF or a multi-file drop. Check progress, result naming and active dictionary selection. Verify the original remains unchanged.
- Open the artifact folder in Explorer. Copy the synthetic file and paste into a separate Explorer folder. Verify that it is a TXT file marked as a demonstration and contains only synthetic content.
- Paste a multi-line example and confirm highlights, original-pseudonym tooltips and occurrence count. Switch sessions with text present and check that copy stays disabled until the new result arrives. Paste the copied result into Notepad to confirm plain text.
- Navigate with the keyboard, cancel deletion once, then confirm it. Confirm that a deleted session's dictionary is unavailable and restart to verify the mock resets.
