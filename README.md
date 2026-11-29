# AnonymApp

AnonymApp is a Windows 11 x64 desktop project for local French document pseudonymization and restoration of pasted LLM responses. **Milestone 1 is a demonstration.** It uses synthetic mappings and never reads or anonymizes the selected file's contents. The frontend has no application server in the bundled Tauri build.

## Start the WSL browser preview

Use Rust 1.88 or newer and Node.js 22.12+ (22.x) or 24.x. Development was tested with Rust 1.100.1 and Node.js 24.12.0.

From the repository root in WSL Ubuntu:

```bash
cd apps/desktop
npm ci
npm run dev
```

Open [http://localhost:1420](http://localhost:1420) in the Windows browser. Vite binds to localhost and uses strict port handling. If WSL localhost forwarding is unavailable, see [the networking override](docs/development.md#milestone-1-commands). Use synthetic files and text only in preview.

## Start the native Windows mock

In a native Windows checkout, use Windows 11 x64, WebView2, MSVC C++ Build Tools with the Windows SDK, Rust MSVC and Node.js. From PowerShell at the repository root:

```powershell
rustup default stable-x86_64-pc-windows-msvc
cd apps/desktop
npm ci
npm run tauri -- dev
```

To build the standalone mock executable without an installer:

```powershell
npm run tauri -- build --target x86_64-pc-windows-msvc --no-bundle --ci -- --locked
```

See the [M1 checklist and verification evidence](docs/milestones/M1-tasks.md), [development guide](docs/development.md), and [requirements matrix](docs/requirements-traceability.md).
