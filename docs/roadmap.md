# Milestones and acceptance gates

Each gate requires reproducible evidence and recorded deviations. M0 is accepted. This document records the approved decisions and future gates. All application work starts in M1 or later.

## M0 — Architecture and migration audit

- **Scope and dependencies.** Inspect the read-only Python source, specifications, tests, lockfile and configuration; review upstream model and Windows documentation.
- **Deliverables.** Seven requested Markdown files, with evidence, design proposals, exclusions and unresolved questions.
- **Acceptance and automated checks.** Verify requested paths, local links, Python source/test references, workspace diff scope and unchanged Python Git status/HEAD. Record the inspected visual reference and limits of source-only analysis.
- **Risks.** Tests with stubs and old specs can overstate current capabilities. Upstream graph interface evidence alone cannot establish parity.
- **Gate.** Audit cross-referenced and verified. Application implementation and Python execution are outside M0.

## M1 — Workspace, interactive mock UI and native Tauri smoke

- **Scope and dependencies.** M0 and Windows build tooling. Create the workspace, platform-independent Rust core boundary and Tauri v2 shell with React, TypeScript, Vite and TailwindCSS v4. Support sidebar/session selection, document selection and progress, active dictionary and live restoration using synthetic states. Use the inspected [UI reference](design/reference-ui.png) as the primary visual guide and include clear active dictionary selection.
- **Deliverables.** WSL browser preview and a Windows-native Tauri smoke build with explicit mock status, realistic synthetic scenarios, errors and empty states.
- **Acceptance and automated tests.** Frontend interaction tests cover selection, file flow, clipboard UI, rapid edits/session switching, keyboard navigation and stale response suppression. Native smoke verifies window startup and rendering on Windows. The manual checklist records the native IPC and desktop integration checks separately. Mock uses synthetic-only inputs and separate state.
- **Risks.** Browser/native capability drift, inaccessible interactions and loss of visual fidelity.
- **Gate.** Demonstrate both previews and successful native startup, with production closed to mock fallback.
- **M1 status.** The developer confirmed the native GitHub Actions x64 release, startup of the downloaded demonstration on Windows 11 and visual approval. The M1 startup and visual gate is complete. Record the remaining individual native checks separately. See [M1 evidence and build configuration](milestones/M1-tasks.md).

## M2 — Native PII inference feasibility

**Accepted.** Both candidates ran on native Windows x64 and WSL. The developer confirmed a disconnected Windows run of direct `ort`. The selected production backend is direct `ort` plus Hugging Face `tokenizers`, using the pinned GLiNER checkpoint and four CPU threads initially. See the [M2 evaluation](benchmarks/M2-gliner-evaluation.md) and [checklist](milestones/M2-tasks.md).

- **Gate.** Verify pinned assets, native disconnected CPU inference, labels and UTF-8 offsets on the benchmark corpus, and typed failure propagation. Record observed latency and headless memory. This gate establishes backend feasibility.
- **Deferred.** Broader parity and detection quality move to M2B, full application memory to M3, and office PC performance to M6. Quantization and further inference performance optimization are optional.

## M2B — PII detection quality assessment and optimization

- **Scope.** Extend synthetic French legal coverage and compare exact spans with sensitive-character coverage. Analyze false negatives and false positives and measure per-category precision and recall.
- **Deliverables.** Broader parity checks, threshold and label configuration tuned on a separate dataset, independent holdout results, and evidence-based recommendations for deterministic rules in M3.
- **Gate.** Review the holdout metrics, remaining gaps and proposed configuration and rules before M3. See the [M2B checklist](milestones/M2B-tasks.md).

## M3 — TXT engine

- **Scope and dependencies.** M2 native backend and completed M2B review. Integrate regex, overlap resolution, generator, session dictionary and restoration using TXT.
- **Milestones.** M3A implements and evaluates the headless TXT engine. M3B integrates the engine, review and export into the Windows desktop workflow and owns native acceptance. [M3A checklist](milestones/M3A-tasks.md)
- **Deliverables.** Production TXT workflow with active dictionary selection, robust reverse lookup and explicit export. Keep session state transient until M5.
- **Acceptance and automated tests.** UTF-8 and invalid-input cases, CRLF/BOM decisions, span/order stability, collisions and exhausted pools, repeated/overlapping entities, exact text segments outside spans, occurrence and canonical restore, no cascading, no regex-only export on inference failure and input file identity unchanged. Measure peak process-tree memory with Tauri, WebView2 and inference active.
- **Risks.** Contextual false negatives, misleading structured values and parity trade-offs around normalizing aliases.
- **Gate.** Before export, every emitted pseudonym resolves uniquely through the session dictionary and the staged output passes integrity checks. Failure cases expose neither the original nor partial output as a successful result. Success copy describes processing status and leaves detection completeness unclaimed.

## M4 — Stabilize the standalone TXT MVP

- **Scope.** Complete the native TXT workflow on Windows 11 x64. Fix operation ownership, review recovery, Save As defaults, case reset and stale UI state. Keep the case dictionary transient.
- **Release gate.** Exercise the exact corrected portable build with pinned assets. Record an interactive standard-user run covering import, review and correction, export, restoration, reset and an isolated second case, including a disconnected run and failure checks. Require regression tests, Clippy, release build and package inventory evidence. [Audit](milestones/M4-audit.md) · [M4 acceptance](milestones/M4-tasks.md)
- **Dependencies.** New document formats and major features remain gated on M4. PDF, OCR, MCP, multilingual expansion and ecosystem integration are outside this milestone.

## M4A — DOCX processing

- **Scope and dependencies.** Deliver the DOCX profile after the M4 TXT gate, using its session, inference and export contracts. Define supported Word parts and safe stripping or rejection behavior.
- **Deliverables.** Targeted DOCX transformer, supported-part matrix and synthetic Word packages for body, tables, headers, footers and other claimed content.
- **Acceptance and automated tests.** Verify cross-run pseudonymization, preserved styles and surrounding structure, no planted leaks in comments/revisions/properties or other retained parts, treatment of unsupported relationships and original-file integrity. Open outputs in Word without repair and review formatting.
- **Risks.** Hidden tracked changes, field codes, text boxes and mixed formatting.
- **Gate.** DOCX earns production-ready status only when formatting, hidden-content and confidentiality tests pass for its documented profile.

## M4B — XLSX processing

- **Scope and dependencies.** Reuse shared package preflight and M3 replacement rules after DOCX is prioritized. Define the supported workbook profile and safe handling of formula, relationship and hidden-content surfaces.
- **Deliverables.** XLSX transformer, supported-part matrix and synthetic spreadsheets with shared/inline strings, styles and hidden structures.
- **Acceptance and automated tests.** Assert correct rewrites across shared-string consumers, preserved styles and supported formulas/references, no planted leaks in hidden sheets/rows/columns, comments, cached or named content, and safe refusal of unsupported books. Open accepted outputs in Excel without repair and review formatting.
- **Risks.** Shared-string aliasing, formula and reference breakage, cached data and external connections.
- **Gate.** XLSX earns production-ready status only when its workbook formatting, hidden-content and confidentiality tests pass independently.

## M4C — PPTX processing

- **Scope and dependencies.** Reuse shared package preflight and M3 replacement rules after DOCX is prioritized. Define the supported slide, notes, master and relationship profile.
- **Deliverables.** PPTX transformer, supported-part matrix and synthetic presentations with styled shapes, hidden slides and notes.
- **Acceptance and automated tests.** Verify text replacement across runs, preserved slide structure and style, no planted leaks in retained notes, masters, alternate text or hidden slides, and safe refusal of unsupported embedded content. Open accepted outputs in PowerPoint without repair and review formatting.
- **Risks.** Text stored outside slides, opaque media or embeddings, and layout changes.
- **Gate.** PPTX earns production-ready status only when its presentation formatting, hidden-content and confidentiality tests pass independently.

For all three Office milestones, test malformed and oversized packages, original file integrity, output validation, inference failure and refusal to expose unverified output. See [Office profiles](architecture.md#office-profiles-for-m4am4c).

## M5 — Secure persistence and Windows integration

- **Scope and dependencies.** M3 and M4A–M4C session/artifact contracts and native Windows APIs.
- **Deliverables.** LocalAppData SQLite storage and recovery with current-user DPAPI for sensitive reversible mapping data, restartable recent sessions, scoped dialogs and text/file clipboard integration.
- **Acceptance and automated tests.** Restart and concurrent-revision cases, corrupt ciphertext and different-user isolation, fault injection during commit/export, checks for plaintext in SQLite pages, indexes, WAL, journals, temporary files, backups and logs, output alias/permission cases, explicit clipboard operations and session switching.
- **Risks.** Crash mismatch across files, implicit clipboard exposure and Windows protected-file recovery constraints.
- **Gate.** Native tests confirm session isolation and consistent recovery, and no confidential dictionary plaintext appears in persisted app or WebView data.

## M6 — Distribution and offline acceptance

- **Scope and dependencies.** M2, M3, all three Office gates and M5, plus pinned resource inventory, Windows signing and clean test machines.
- **Deliverables.** Signed offline installer, candidate portable package if qualified, notices/SBOM and acceptance evidence.
- **Acceptance and automated tests.** CI builds on native Windows, verifies imports/hashes and runs disconnected end-to-end workflows. Network-enabled monitoring confirms no app egress/listener. Standard-user installation, startup, real-model processing, export, reboot/restart, update, uninstall and model/DLL failure all have verifiable outcomes. Qualify shell, restoration, inference and memory performance on the [reference 8 GB office PC](development.md#provisional-performance-objectives). Use a separate Office test VM for structure and rendering.
- **Risks.** WebView2 servicing, native dependency omissions, model/installer size and degraded CPU performance.
- **Gate.** Every advertised package passes [clean-machine acceptance](development.md#clean-machine-acceptance), including first use offline without manual prerequisites. The initial release requires TXT, DOCX, XLSX and PPTX with all format gates passed. Publish only independently passing distribution packages.
