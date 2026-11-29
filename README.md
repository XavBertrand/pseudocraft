# PseudoCraft

PseudoCraft is a Windows 11 x64 desktop project for local French document pseudonymization and restoration of pasted LLM responses. **Milestone 1 is a demonstration.** It uses synthetic mappings and never reads or anonymizes the selected file's contents. The frontend has no application server in the bundled Tauri build.

## Start the WSL browser preview

Use Rust 1.88 or newer and Node.js 22.12+ (22.x) or 24.x. Development was tested with Rust 1.100.1 and Node.js 24.12.0.

From the repository root in WSL Ubuntu:

```bash
cd apps/desktop
npm ci
npm run dev
```

Open [http://localhost:1420](http://localhost:1420) in the Windows browser using WSL NAT networking and localhost forwarding. Use synthetic files and text in preview.

## Run the Windows demonstration build

Use the **PseudoCraft Windows demonstration** GitHub Actions workflow to build and download the Windows x64 executable. The [download and setup procedure](docs/development.md#obtain-the-m1-windows-demonstration-build) covers manual dispatch, WebView2 and the optional installer.

See the [M1 checklist and verification evidence](docs/milestones/M1-tasks.md) and [requirements matrix](docs/requirements-traceability.md).
