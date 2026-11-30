# Implementation plan — stabilize the standalone TXT MVP

The [initial audit](../../docs/milestones/M4-audit.md) records priorities. Reuse the Rust core, in-memory workspace, Tauri IPC and portable assembler. Keep paths in native Rust. Exercise Save As orchestration by injecting the dialog's result into the same Rust transaction called from Tauri. Preserve the existing Windows file checks. Exercise UI transitions with synthetic React tests and run the delivered binary on Windows for actual dialog, filesystem and WebView behavior.

The [tasks](tasks.md) track implementation and evidence. The earlier Python specs remain migration references. Use the existing M3B package pipeline and pin verification to the exact candidate before release.
