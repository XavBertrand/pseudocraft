# M4 — Standalone TXT acceptance

**Release gate open.** See the [baseline audit](M4-audit.md) and [SpecKit tasks](../../specs/001-stabilize-txt-mvp/tasks.md).

## Verification on the development machine

- Formatting, whitespace checks, Clippy for Windows MSVC release targets with warnings denied, Linux native-core Clippy, the Tauri version check, TypeScript/Vite release build, and all 28 frontend tests passed.
- All 29 Rust tests passed as native Windows x64 release binaries, including the pinned GLiNER tests, real TXT export and restoration, invalid asset rejection, guard lifetime, stale selection, reset isolation and given-name substitution. The baseline frontend reproduced review recovery and case-switch failures before the corrections. The mixed name pool also produced a wrong-category substitution in the new test before the fix.
- A native release rebuilt from `02b3686` reproduced the generic filename and the busy error after accepting Save As. The download available on the development machine already exported successfully with the old generic name.
- The experimental executable was cross-built from WSL with the Windows MSVC target and a locally provisioned SDK. The existing PowerShell assembler verified Windows CRT signatures, the pinned model and tokenizer, and the CPU runtime. All 24 package inventory entries passed SHA-256 verification. The exact executable reached model-ready state on Windows 11 with system WebView2.
- The executable SHA-256 is `2e2933dab5bd87f96ea20db14e8d60cef69044a69c88991ad20be4d84001cac2`. The `SHA256SUMS` manifest SHA-256 is `2ff963a1bc18be65f2986a877fb8dbfec73b2b94ee053e2979900b71357e8137`.
- The developer machine ran Windows build `26300` with system WebView2 `158.0.4370.45` and a non-elevated token. An automated desktop pass used the real native Open and Save As dialogs and a synthetic `validation_pseudocraft.txt`. It excluded one detected entity, cancelled the first export, and accepted `validation_pseudocraft.anon.txt` in the source directory on retry. It verified the original SHA-256, export BOM and CRLF, and matching gender categories for two replaced given names. It restored an emitted identity, reset the case, and completed a second export and restoration in the same process. The second case returned zero restorations for the first case's emitted key.
- A targeted scan found zero plaintext matches for three synthetic markers in 468 files from isolated WebView test profiles, using UTF-8 and UTF-16LE. Broader app storage and process-tree observation remain in the acceptance matrix.
- Manual span addition passed the React offset and review tests and the Rust rewrite tests. The desktop automation could not reliably select the target text range, so pointer-based addition on the Windows package remains a manual check.
- A copy of the exact package was reverified in `Downloads\PseudoCraft-Windows-x64-TXT-M4-GENRE`. The clean-machine disconnected run, network observation, and remaining matrix rows still gate release.

## Manual Windows acceptance

Record Windows and WebView2 versions, package checksum, user privilege level, network conditions and pass/fail for each row. Use a fresh Windows 11 x64 standard-user environment and the same extracted package throughout. Use synthetic input such as `Contact : essai@bureau.invalid.` plus an invented name and a manually marked identifier. Keep an independent second fixture with distinct text.

| Check | Expected outcome |
| --- | --- |
| Start from an extracted package with networking disconnected. | The UI opens in experimental mode and the pinned model becomes ready. |
| Cancel Open, then import with Open. Repeat with native file drop. | Cancellation returns to an idle workspace. A valid TXT opens one review. Unsupported formats and invalid UTF-8 return actionable errors and do not replace the active case. |
| Exclude a detection, add a corrected span, then confirm. | Review shows the corrected spans. Export becomes available after verified rewriting. Cancelling review leaves the preceding case usable. |
| Review and export titled and untitled synthetic French names. | The generated given names agree with clear honorifics or supported given names. Unknown or ambiguous names receive unisex substitutions. Exact restoration and alias consistency still hold. |
| Open Save As, inspect the folder and proposed name, cancel, then save. | The initial folder contains the source and the name ends in `.anon.txt`. Cancellation creates no file. Retry exports validated bytes with no busy error. |
| Try the original path, a hard link, an existing destination and a directory without write permission. | The app refuses each unsafe destination. Check the original and existing destination hashes. A new valid path succeeds after a refusal. |
| Paste an emitted key and restore. Verify text clipboard, Explorer reveal and file clipboard. | The active dictionary restores the exact source value. File actions verify the export's identity and bytes. Repeat after changing the export and check that file actions refuse it. |
| Cancel reset, then confirm it. Process a second case without restarting. | Cancellation preserves the case. Confirmation removes the active dictionary, clears the text panels and keeps published files. The second case restores its own keys and cannot use the preceding case's mapping. |
| Close with a pending review or active case, cancel, then confirm. | Cancel leaves the workspace usable. Reopen to an empty workspace with prior exports still on disk. |
| Remove one mandatory asset and corrupt another in separate disposable package copies. | Readiness fails and import stays unavailable. |
| Repeat with networking available while observing PseudoCraft and its WebView2 process tree. Search app-managed files for planted markers. | Record egress, listeners and traces. A disconnected run demonstrates functional autonomy. |

## Remaining limitations

- TXT is UTF-8, at most 1 MiB, from a supported local directory. Dictionaries last for the lifetime of a case in the current process. Model detection can miss entities. Restoration uses exact, case-scoped pseudonyms.
- Given-name classification uses French honorifics and a curated local list. It supports lexical and grammatical consistency on recognized cases. Unknown names, ambiguous names and conflicting honorifics use the unisex pool.
- Native dialogs and review can be cancelled. A running ONNX inference completes in the background worker before the next import can proceed.
- This candidate uses Windows 11 system WebView2. Portable qualification still needs a clean standard-user environment. Fresh, independent confidentiality evidence and adversarial directory replacement tests remain open.
