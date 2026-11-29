# Development and Windows distribution

## Development environments

M1 provides a Cargo workspace with `crates/anonym-core` as the default member and the native app at `apps/desktop/src-tauri`. The frontend uses React, TypeScript, Vite, TailwindCSS v4 and lucide-react. Keep toolchain and frontend dependencies pinned with Cargo and package-manager lockfiles.

- Develop core and frontend in the WSL Ubuntu filesystem using RustRover and Codex. Run Cargo format, lint and headless tests plus frontend type checks, tests and production asset build. Run native-only tests separately on Windows. Keep development caches and later model dumps out of source control.
- Run Vite's local development server with synthetic mock data only. Open the forwarded loopback URL in a Windows browser, using WSL localhost forwarding where enabled. Keep HMR and browser-preview packages out of the release. The browser preview displays mock mode prominently.
- Build native Tauri on Windows using the `x86_64-pc-windows-msvc` Rust target, Microsoft C++ Build Tools/Windows SDK, Node and the Tauri CLI. Use a Windows checkout or CI runner so build paths and artifacts can be reproduced without WSL. M1 tests native IPC and window startup with synthetic data. Linux frontend preview does not validate Windows packaging. [Tauri prerequisites](https://v2.tauri.app/start/prerequisites/)
- For Python parity, use an isolated copy outside the reference repo with its own environment, synthetic fixtures, pinned local models, working/cache directories outside the reference tree and disabled egress. Inspect tests for runtime writes before executing. Store only synthetic baselines, metadata and hashes in the Rust repo. Python may support development export and comparison; Windows end users need no Python.

## Milestone 1 commands

Use Rust 1.88+ and Node.js 22.12+ (22.x) or 24.x. Use the checked-in Cargo and npm lockfiles.

From the repository root in WSL Ubuntu:

```bash
cargo fmt --all -- --check
cargo clippy -p anonym-core --all-targets -- -D warnings
cargo test -p anonym-core
cd apps/desktop
npm ci
npm run test
npm run build
npm run dev
```

Open `http://localhost:1420` from Windows. If WSL localhost forwarding is disabled, bind only to the WSL IPv4 address using `npm run dev -- --host <WSL-IP>` and open `http://<WSL-IP>:1420` from Windows. Use synthetic data only. Browser clipboard access may be unavailable on a plain HTTP IP origin. The Windows native dev URL remains localhost.

From a Windows-native checkout with MSVC C++ Build Tools, Windows SDK, WebView2 Runtime and Node.js installed:

```powershell
rustup default stable-x86_64-pc-windows-msvc
cd apps/desktop
npm ci
npm run test
npm run tauri -- dev
```

After closing the dev window, run `npm run tauri -- build --target x86_64-pc-windows-msvc --no-bundle --ci -- --locked` from `apps/desktop`, then `cargo test --workspace --locked` from the root. From the repository root, run `target/x86_64-pc-windows-msvc/release/anonymapp.exe` with networking disconnected for the Windows smoke test. This verifies the bundled UI without a Vite dev server. The [Windows CI workflow](../.github/workflows/windows.yml) builds and tests. Use the [manual checklist](milestones/M1-tasks.md#manual-ui-acceptance) for actual Windows interactions.

## Deployment choices

| Area | Proposed Windows strategy |
| --- | --- |
| Installer | Evaluate signed NSIS as the primary per-user installer and MSI for managed deployments. Tauri supports online bootstrap modes, an Evergreen offline installer and Fixed Version packaging. Prefer Fixed Version for predictable app-owned offline operation, with an offline update/rebuild cadence for WebView2 security fixes. Evergreen offline install works without internet during setup but automatic runtime servicing belongs to Windows policy and requires validation against the runtime network boundary. [Tauri Windows installer](https://v2.tauri.app/distribute/windows-installer/) · [Microsoft WebView2 distribution](https://learn.microsoft.com/en-us/microsoft-edge/webview2/concepts/distribution) |
| Portable | Evaluate a signed executable in a ZIP alongside fixed WebView2, CPU ORT DLLs, model assets and notices, with resources resolved relative to a trusted install directory. Extract the full bundle before running. Keep reversible state in LocalAppData under the current Windows account. Portable binary distribution does not promise portable dictionaries. Validate directory permissions and a clean machine before offering it. |
| ONNX Runtime | Pin `ort`, native CPU runtime version/ABI, architecture and required DLLs. Prefer a pinned app-local runtime subject to loader and ABI tests. Compare static linking only if build, licensing and diagnosability warrant it. Load shipped libraries with constrained search paths and no user/environment override in production. Inspect MSVC/UCRT dependencies and provide any needed redistributable offline in accordance with its terms. Record provenance, hashes and sizes, and test missing/wrong DLLs. [ONNX Runtime installation](https://onnxruntime.ai/docs/install/) · [ort](https://github.com/pykeio/ort) |
| Models | Provision only in the build/release pipeline. Bundle the model graph, external tensors if used, tokenizer/config, manifest and license/notice files. Pin source commit, backbone assets, exporter versions and transformation recipes. Verify digests and formats on startup before a real inference probe. No user cache discovery, PATH-dependent inference engine or model bootstrap at runtime. Assess installation size, first-launch disk I/O, cold/warm latency and peak RSS on representative Windows hardware. |
| Paths and clipboard | Use LocalAppData for SQLite session storage with DPAPI-protected mapping data and for app-owned WebView data, install resources for model/runtime assets and native save dialogs for exports. Support non-ASCII and long paths within the tested platform settings. Native text copy uses Unicode and file copy uses `CF_HDROP` with completed user-selected output paths. Test paste into Explorer and selected target editors. Text-only clipboard plugins do not satisfy file copy. [Windows known folders](https://learn.microsoft.com/en-us/windows/win32/shell/knownfolderid) · [Windows clipboard formats](https://learn.microsoft.com/en-us/windows/win32/dataxchg/clipboard-formats) |

Track distribution license notices for bundled Microsoft and model assets separately from Rust crates. Produce an SBOM, sign executable/installer, and verify bundle checksums. Do not let startup fetch any missing prerequisites. Scope first release tests to Windows 11 x64, with any architecture expansion independently qualified.

## Provisional performance objectives

Use an ordinary Windows 11 x64 office PC with 8 GB RAM and no dedicated GPU as the reference class. Aim for shell startup in approximately 2 seconds, excluding model initialization, live restoration in approximately 100 ms for typical LLM responses, and peak application memory below 2 GB where practical. These are engineering objectives pending M2 measurements.

Measure time to an interactive window separately from model-ready time. Measure restoration from input change to visible result, recording debounce and Rust processing separately. Record latency and peak process-tree memory including WebView2 and ONNX Runtime under representative workload. Use synthetic inputs, document text and dictionary sizes alongside hardware and model details, and refine the objectives with M2 results.

## Clean-machine acceptance

Use a clean Windows 11 VM snapshot, standard user, no Python, Node, Rust, Office or model caches for the core run. Test each shipped distribution both with networking blocked and under observation with networking available. Audit application process-tree traffic and listening sockets, including child runtimes. Exercise fixed runtime startup without relying on a machine-wide WebView2 install where feasible. Test restart, package upgrade, uninstall behavior, Unicode paths, clipboard, model/DLL removal, reopening protected sessions and original-file integrity. Use a separate licensed Office VM for open/repair and visual-format checks. Capture only synthetic evidence and record package size, model hash, cold/warm latency and peak memory. Gate every advertised format and distribution independently.
