# AnonymApp development instructions

AnonymApp is a Windows 11 x64 standalone desktop application for reversible pseudonymization of French legal documents and local restoration of pasted text. Follow the current gate in [the roadmap](docs/roadmap.md). M0 is accepted. Its decision update authorizes documentation only.

- Keep `/home/xavier/PycharmProjects/AnonymApp` strictly read-only. Use synthetic data and an isolated copy for any later Python baseline execution. Preserve verified behavior and record deliberate deviations in [the migration audit](docs/migration-from-python.md).
- Keep business logic in the Rust workspace, with `anonym-core` independent of Tauri and Windows. Use Tauri v2 and React, TypeScript, Vite and TailwindCSS v4 for the desktop shell. Keep browser preview synthetic and explicitly marked as mock.
- Ship a local CPU application with bundled assets, no Python runtime, no application HTTP listener, no runtime network calls or telemetry. Missing or invalid production assets must block affected operations.
- Use SQLite for persistence and protect sensitive reversible mapping data with current-user Windows DPAPI. Validate storage and recovery in M5. Keep document text, paths, entity values and pasted responses out of logs and browser storage. Use narrow native commands and protect the original file from every export path.
- Assign stable, collision-free session pseudonyms before rewriting. Verify that the dictionary reverses the actual emitted pseudonyms and validate output integrity before export. On mandatory inference or processing failure, block success and export. Technical success establishes that processing and checks completed. PII detection can still miss content.
- Qualify TXT in M3, DOCX in M4A, XLSX in M4B and PPTX in M4C. All four are required for the initial release. Advertise each format as production-ready only after it passes its own gate.
- Use [the security requirements](docs/security.md), [development instructions](docs/development.md), and [traceability matrix](docs/requirements-traceability.md) when implementing and verifying each milestone. Report tests actually run and unresolved gates.
