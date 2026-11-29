# PseudoCraft architecture

## Status and scope

**Approved.** Build a standalone Windows 11 x64 application with a Cargo workspace, platform-independent Rust core, Tauri v2 and React/TypeScript/Vite/TailwindCSS v4. Develop in WSL Ubuntu using RustRover and Codex, with native Windows compilation and distribution. Bundle local CPU inference and assets for offline operation. The runtime has no Python dependency, application HTTP server, cloud services or telemetry. Persist session state in SQLite with sensitive reversible mapping data protected by current-user Windows DPAPI, subject to M5 implementation and security validation.

**Initial release.** TXT, DOCX, XLSX and PPTX are required. Python supports only TXT. Qualify Office formats independently in M4A–M4C, starting with DOCX after TXT. Production-ready claims require the applicable formatting, hidden-content and confidentiality checks to pass. The supported feature profile inside each Office format remains open. Release exclusions include PDF/OCR, binary Office formats, macro-enabled or encrypted Office files, classic and Ollama engines, GPU inference, web/CLI compatibility, plaintext dictionary exchange and automatic migration of Python storage. Cross-device workflows and full case-management history remain deferred.

**UI reference.** [reference-ui.png](design/reference-ui.png) is present and was inspected during the M0 decision update. The reference image retains the original mockup title. The current app title is PseudoCraft. Use its light single-window layout, left recent-document sidebar, upper drop area and result actions, and paired paste/restoration fields below. Keep the active dictionary visible in that layout. Use no extra dashboard, navigation or settings. Adapt result copy to distinguish completed processing from detection completeness, and apply each format’s production-readiness gate to the selection copy.

## Component boundaries

| Component | Ownership |
| --- | --- |
| `anonym-core` | Platform-independent Rust spans, detection post-processing, pseudonym assignment, session dictionary rules, restoration, and document transformations. Test with supplied detections independently of any model. |
| Native inference adapter | Load pinned local model/tokenizer through the M2-selected implementation. Return typed raw detections and explicit failures. Keep ONNX Runtime FFI outside the pure Rust core. One CPU model session reused across jobs, with bounded work off the UI thread. |
| Tauri application | Job orchestration, trusted native file selection, Windows storage and clipboard integration, narrow DTOs and sanitized results. An active dictionary is addressed by native session ID and revision. |
| Frontend | One simple, polished French-language window, recent sessions on the left, document selection/processing/export above, live response restoration below, and a visible active dictionary. Keep pasted text and previews transient. No detector, dictionary persistence, filesystem API or direct model access in JavaScript. |

Keep the inference boundary callable with fixture detections. Begin with a concrete TXT path and add the Office adapters in M4A–M4C. A common document representation should only carry the text, validated positions and structural context that the implemented adapters need. Use immutable UTF-8 source slices and half-open byte offsets inside the core. Convert Python code points, tokenizer offsets and UI UTF-16 indices explicitly at their boundaries.

## M1 implementation

`crates/anonym-core` owns the typed contracts and in-memory synthetic workspace. The Tauri app uses managed Rust state, session-scoped commands and Rust-side native file selection and drop events. Its Windows file actions materialize a labelled synthetic TXT artifact in an app-owned temporary directory and use Explorer or `CF_HDROP`. The source file is never opened and only its leaf name is held in session memory.

The Vite preview explicitly selects a TypeScript mock in development. Both mocks share fixtures and the restoration contract under `tests/fixtures`. The bundled frontend requires native IPC. Native invocation errors stay visible, and the reserved production mode is unavailable. See [M1 verification](milestones/M1-tasks.md) for the browser checks, successful Windows startup and remaining individual Windows checks.

## M2 inference decision

The benchmark uses a headless workspace member alongside the desktop. Direct CPU ONNX Runtime through `ort` and Hugging Face `tokenizers` is the selected adapter design based on confidence parity and explicit control of Unicode alignment. The inference trait and checked byte spans live in `anonym-core`, and the adapter and runtime dependencies are outside it. M3A moved direct inference into the optional native feature of `anonym-core`. M3B uses that feature only in the experimental desktop build. [Quantitative evaluation](benchmarks/M2-gliner-evaluation.md)

## Session and operation flow

1. Select or create a document session and show the active dictionary. Propose a case-like session that can hold multiple documents so repeated entities retain the same pseudonym. An unrelated document can begin a separate session.
2. Open the original read-only, preflight the format and collect contextual text. Require successful GLiNER inference, combine it with deterministic rules and resolve spans. Reserve stable, collision-free session pseudonyms before rewriting. Any mandatory inference failure blocks processing and export.
3. Stage the rewritten output privately. Verify output integrity and confirm that the active dictionary reverses every emitted pseudonym to its intended source. Commit the dictionary revision and artifact association coherently, leaving prior state usable on failure. Serialize session writes or reject stale revisions.
4. Debounce live restoration over pasted input with the selected dictionary revision. Run locally in Rust, ignore stale requests after text or session changes, and preserve unmatched text with a clear match count. Restoration can run with a valid dictionary and an unavailable detector.
5. Export only verified output to an explicitly selected new file and preserve the original. Failed or incomplete jobs cannot present an original or staged file as protected. The UI reports technical processing success separately from PII detection coverage and prompts review before sharing. Keep original occurrences if needed for exact structural restoration tests. Free-form text restores canonical originals for recognized pseudonyms and approved variants, without reconstructing arbitrary LLM paraphrases.

For restoration, propose a single pass over the supplied input with longest boundary-valid matches and no cascade through restored text. Match exact pseudonyms first and allow only normalized variants that resolve uniquely. Treat altered or ambiguous mentions conservatively. For generation, retain the French lexical pools and useful shape rules where licensed, use per-session randomness or a keyed seed, and provision reserved/synthetic contact values. The actual historical dictionary controls consistency when a session reopens. See [the migration audit](migration-from-python.md) for deliberate differences.

## Office profiles for M4A–M4C

Use targeted OOXML ZIP/XML edits. Inventory all ZIP entries, OPC part types, namespaces and relationships before rewriting. Coalesce text across adjacent inline runs within a paragraph or cell while preserving a map to the original XML nodes. Apply changes back to those nodes with preserved surrounding styles and valid XML whitespace. Define and test how replacement text takes the first covered run's style across mixed formatting. Preserve surrounding layout, styles, numbering and supported structures. Longer replacements can change wrapping and pagination.

- **M4A DOCX:** include body, tables, headers and footers, footnotes/endnotes where validated. Include drawing text and alternate/accessibility text only through an explicit tested handler. Strip custom properties and scrub core/extended properties. Detect comments, tracked changes, field instructions/caches, custom XML and document variables. Remove only with a validated relationship-aware policy or reject.
- **M4B XLSX:** inventory shared strings, inline/rich strings, sheet names, hidden sheets/rows/columns, comments, defined names, formula literals/caches, hyperlinks, pivots, connections and embedded objects. Shared-string updates must account for all consumers. Reject workbooks where a rewrite would invalidate formulas, cached content or references.
- **M4C PPTX:** inventory slides and hidden slides, notes, layouts/masters, comments, shape text and alternative text, charts, multimedia and embedded content. Handle approved parts and reject unsupported structures.
- **Across formats:** classify every part as handled, safely stripped or rejected, including thumbnails, author names, relationship targets, digital signatures, custom XML and opaque payloads. Plain images or logos can contain PII. Require a proven policy or reject them in the initial profile. Never resolve external relationships. Reject unknown content with a specific reason and publish no output. Validate package integrity and inspect the ZIP again after transformation.

Office acceptance requires package-level leakage inspection with planted synthetic markers, structural comparisons and real Windows Office open checks. OOXML parsing alone certifies neither confidentiality nor rendering fidelity. [ECMA-376](https://ecma-international.org/publications-and-standards/standards/ecma-376/)

See [security](security.md) for trust boundaries and [development](development.md) for Windows packaging.

## M3B experimental desktop workflow

The build flag selects the Rust command registry at compile time. The experimental registry owns one asynchronously loaded CPU model. An exclusive native operation guard serializes imports and native file actions. The app retains the original TXT snapshot and source identity through a single pending review token. Approval validates the edited ranges, generates an output and commits one in-memory document session with the immutable M3A dictionary revision. Save As only publishes the approved bytes. A changing native selection lease scopes restoration, exports and clipboard actions to the active session. [M3B lifecycle and acceptance](milestones/M3B-tasks.md)
