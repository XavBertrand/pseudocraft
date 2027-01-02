# PseudoCraft development instructions

PseudoCraft is a Windows 11 x64 standalone desktop application for reversible pseudonymization of French legal documents and local restoration of pasted text. Follow the current gate in [the roadmap](docs/roadmap.md). M0 is accepted. M4 is the open Windows release gate for the standalone TXT workflow. See [M4 acceptance](docs/milestones/M4-tasks.md) and the roadmap for the Craft milestones.

- Keep `/home/xavier/PycharmProjects/AnonymApp` strictly read-only. Use synthetic data and an isolated copy for any later Python baseline execution. Preserve verified behavior and record deliberate deviations in [the migration audit](docs/migration-from-python.md).
- Keep business logic in the Rust workspace, with `anonym-core` independent of Tauri and Windows. Use Tauri v2 and React, TypeScript, Vite and TailwindCSS v4 for the desktop shell. Keep browser preview synthetic and explicitly marked as mock.
- Ship a local CPU application with bundled native runtime libraries, no Python runtime, no application HTTP listener or telemetry. At startup, verify the local GLiNER, OCR and optional orientation caches without contacting the network. Only an explicit model installation action may download pinned assets over HTTPS. The one other application network use is the update of the portable build: unless turned off, a startup check asks GitHub for a newer release, and only an explicit click downloads it ([security](docs/security.md#updates-of-the-portable-build)). A verified cache is reused offline. Missing or invalid production assets must block affected operations.
- Use SQLite for persistence and protect sensitive reversible mapping data with current-user Windows DPAPI. Validate storage and recovery in C01. Keep document text, paths, entity values and pasted responses out of logs and browser storage. Use narrow native commands and protect the original file from every export path.
- Assign stable, collision-free session pseudonyms before rewriting. Verify that the dictionary reverses the actual emitted pseudonyms and validate output integrity before export. On mandatory inference or processing failure, block success and export. Technical success establishes that processing and checks completed. PII detection can still miss content.
- Qualify the TXT distribution in M4, prioritize PDF in C04–C08, then qualify DOCX, XLSX and PPTX independently in C09–C11. Use the supported-format profiles and release gate in the roadmap before advertising production readiness.
- Use [the security requirements](docs/security.md), [development instructions](docs/development.md), and [traceability matrix](docs/requirements-traceability.md) when implementing and verifying each milestone. Report tests actually run and unresolved gates.
## Product boundaries and maintainability

- Keep file chooser and drag-and-drop as thin adapters to one native document
  import decision. Use typed outcomes for review, preview, refusal and
  cancellation. Do not select an untrusted file's processing path only from its
  name or browser MIME type. Keep case selection/revision validation and
  operation guards on the native side; reject stale results.
- Keep OCR extraction separate from consent and export. A single explicit
  document-wide action accepts the generated projection and any user edits;
  inspecting individual pages is optional. Recheck the session, source and
  current version of every override on the native side. Block technical gaps
  unless the user supplies a correction or explicitly omits that page; retain
  neutral markers for unreadable passages. A failed worker must not silently
  become exportable or run with weaker confinement. Build OCR-derived PDFs
  from accepted text only; never reuse original images, metadata or hidden
  layers. Preserve DPAPI, producing dictionary revisions, source identity and
  existing resource limits.
- Separate UI orchestration, runtime/model lifecycle, parsing/rendering, OCR
  structure, and worker transport/security. Follow [ARCHITECTURE.md](ARCHITECTURE.md).
  Keep research scripts/results and qualification-only probes out of runtime
  dependencies and artifacts; explicitly document and test any shared code.
- Use small, reviewable commits: mechanical moves, behavior, qualification
  data and packaging have different reviewers. For large changes, quantify
  additions/deletions by scope, not as one source-LOC number. Do not move
  code merely to hide churn; describe what couples or no longer couples.
- Preserve verified cache reuse offline and separate OCR/GLiNER status.
  Never bypass organizational network restrictions. Test normal and failure
  outcomes with synthetic data; distinguish build, runtime, privacy and
  clean Windows acceptance evidence.

## Git integration and stable releases

- Start every functional branch from `develop`; target `develop` in its
  pull request. Never integrate feature work directly into `master`. Keep
  stacked PRs attached to their qualification reference until separate
  measurements are preserved, then retarget the integration PR to `develop`
  without rewriting qualified commits.
- `master` is the stable line. Use dedicated promotion PRs from `develop`
  to `master`, with complete qualification and explicit owner approval for
  every release. No development-only acceptance carries over. Do not publish
  a release, installer or portable ZIP during branch integration.
- For both targets, require Rust tests and strict Clippy, functional and
  restoration/integrity tests, Windows CI, and execution and archival of
  the privacy benchmark. For a promotion, run the full qualification,
  including the relevant independent suites and Windows document-to-export
  checks. Archive counts and evidence only, not client documents or binaries.
- Keep `Confidentialité · non-régression` unchanged. The PR workflow compares
  against its actual target SHA: `develop` for incremental integration,
  `master` for promotion. Reject any newly introduced critical leak,
  restoration or integrity regression, or coverage workaround. Keep
  unresolved historical findings counted. The owner's acceptance of the
  two M7.1 critical OpenPII exports is recorded in PR #29 and applies only
  to integration in `develop`, never to promotion, and is not an exception
  in the policy or its reports.
- Keep the paired M7.0 reference (`6cbc253dd1a7666a7221cceda1f58b75e4b96624`),
  frozen M7.1 engine (`bfebc606db912d2a064978c672a84e83367afe7a`), and the
  exact M7.2 context and formats revisions/reports in [PR #30](https://github.com/XavBertrand/pseudocraft/pull/30).
  Compare the same documents, annotations, evaluator and pinned model;
  never score only a hand-selected subset as the complete campaign.
- GitHub branch rules are owner-managed. Do not loosen a rule or use a
  bypass. On both branches require pull requests and GitHub Actions checks
  `windows-experimental`, `compare` (M7 quantitative),
  `compare-engines (combined)` (full campaign), and
  `Confidentialité · non-régression`. Keep existing checks on `master`.
  Run both synthetic LPAC jobs when changing the sandbox or worker, and
  record their results in full promotion evidence.
