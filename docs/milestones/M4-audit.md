# M4 initial audit — Windows standalone TXT

Baseline `1aeb4bb`. M4 is a release gate for the standalone TXT MVP. It precedes the Office milestones. The Python SpecKit project is a read-only migration reference. The Rust workspace has no local SpecKit feature at the baseline.

`anonym-core` owns inference, detection, rewriting, inverse verification and restoration. The experimental Tauri backend owns native dialogs, per-case artifacts and selection revisions, publication and clipboard access. React owns review, active selection and asynchronous presentation. Keep these boundaries. Each approved TXT already receives a fresh in-memory dictionary. Publication verifies staged bytes and uses a no-replace destination. [Architecture](../architecture.md) · [Security requirements](../security.md) · [Traceability](../requirements-traceability.md)

## Prioritized findings

| Priority | Finding | Evidence at the baseline |
| --- | --- | --- |
| P0 | A download reported a permanent busy error after accepting Save As. | The pre-fix command acquired the exclusive guard twice. `1aeb4bb` removes the nested acquisition. Existing backend tests called the workspace directly, bypassing the failing command. |
| P0 | The portable release lacks recorded acceptance of the full interactive path. | The pipeline verifies resources and executes a model/workspace test. Its test bypasses native Save As and the WebView. The historical Windows launch verified model readiness. |
| P1 | Export starts with a generated ID and the system dialog's default directory. | The workspace uses `PseudoCraft-<id>.txt` and the command supplies only the name. |
| P1 | Pasted text survives a case change or deletion. | The next selected dictionary receives retained input automatically. Deletion dismisses its confirmation before IPC resolves and leaves other controls enabled while it is outstanding. |
| P1 | A failed review fetch can leave a native draft pending with no visible review. | Rust commits the draft before returning its token. React reports fetch failure, and subsequent imports fail with `review_pending`. Recovery currently runs at startup only. |
| P2 | Processing labels and feedback are incomplete for cancellation and Windows failures. | Save As cancellation returns `null`. The UI silently drops it. Restoration uses the generic error mapping even in the experimental backend. The old guard name refers to import despite covering other operations. |

The audit also identified a filesystem hardening question. Windows ancestor checks are path based, so concurrent replacement of an ancestor during export needs dedicated fault-injection evidence. Track this under Windows acceptance and security hardening. The approved TXT workflow is bounded to trusted local directories.

## Stabilization sequence

1. Exercise the actual Rust export orchestration with a substituted destination picker. Verify exclusion during the dialog, cancellation and retry, stale selection and no-replace publication. Derive Save As directory and `.anon.txt` name from the selected source inside Rust.
2. Make reset an explicit, confirmed deletion of the active transient case. Clear pasted/restored text at case boundaries. Hold controls through pending deletion, suppress late responses and recover pending reviews in place. Keep native dialog and review cancellation and make their outcomes visible. An in-flight ONNX call runs to completion.
3. Run frontend and Rust checks, real-model integration, release build and portable inventory validation. Gate release on a standard-user interactive run of the exact corrected Windows package with synthetic documents and network disconnected. Record failures, limitations and separately outstanding privacy checks.

[Specification](https://github.com/XavBertrand/pseudocraft/blob/04a9f180c3d0b7ffab8f77d5c833211015ca47ce/specs/001-stabilize-txt-mvp/spec.md) · [Plan](https://github.com/XavBertrand/pseudocraft/blob/04a9f180c3d0b7ffab8f77d5c833211015ca47ce/specs/001-stabilize-txt-mvp/plan.md) · [Tasks](https://github.com/XavBertrand/pseudocraft/blob/04a9f180c3d0b7ffab8f77d5c833211015ca47ce/specs/001-stabilize-txt-mvp/tasks.md)
