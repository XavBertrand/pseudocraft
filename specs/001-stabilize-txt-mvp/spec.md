# Feature specification — stabilize the standalone TXT MVP

**Status** In progress. M4 blocks subsequent feature development until the release gates pass.

## User stories and acceptance

1. Import a synthetic UTF-8 TXT on Windows, review detected categories and spans, exclude a span, add a corrected span, then confirm. The app creates an exportable case only after successful inference, rewrite and inverse verification. Invalid or cancelled work leaves the prior case intact.
2. Export a reviewed case. Save As proposes `<source stem>.anon.txt` in the imported file's directory. A new local path publishes the verified TXT. An existing local TXT requires explicit replacement confirmation. A changed destination requires a new export attempt. Cancelling preserves both the destination and the case. Original paths and aliases remain protected.
3. Paste emitted pseudonyms and restore their corresponding values under the selected case. Reset the case with confirmation. After reset the dictionary and pasted/restored text are gone, and the published TXT is still available on disk. A second case can complete without restart and stale requests cannot restore or export under the preceding selection.
4. Extract the exact Windows x64 portable candidate, provision the pinned GLiNER cache, then run with networking disconnected on a standard account. Verify startup, model readiness, the full workflow and typed failures for missing or corrupt mandatory resources. The package carries the CPU runtime and notices and uses system WebView2.

## Requirements

- **FR-001** Keep TXT import, review, rewrite, export and restoration local and available through the normal Tauri UI.
- **FR-002** Serialize exclusive operations. Handle dialog cancellation, errors and retries without hanging the workspace. Recheck the selection when publishing and isolate in-flight responses.
- **FR-003** Keep mappings and text transient. Clear pasted and restored text when switching or resetting cases. Reset removes the active mapping after confirmation.
- **FR-004** Verify the ONNX Runtime in the portable package and the GLiNER model and tokenizer in the per-user cache. Install or repair the cache from the pinned anonymous GitHub release with progress and retry. A verified cache makes no network requests. Fail closed if required resources are unavailable or invalid.
- **FR-005** Preserve the apparent gender of substituted French given names using adjacent or selected honorifics and a small local name list. Use a unisex given name when the available evidence is unknown or conflicting. Preserve session assignment and exact restoration.
- **NFR-001** Keep texts, paths and mappings out of logs and persistent frontend storage. Use synthetic data for verification. Keep the existing offline architecture and exclude PDF, OCR, Office and MCP from this milestone.
- **SC-001** Formatting, Clippy, tests and a Windows release build pass. Record the artifact checksum and complete the interactive acceptance matrix before closing the gate.
