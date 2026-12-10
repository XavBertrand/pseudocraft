# Markdown replacement: decision record and qualification contract

Status: no external-path replacement. No implementation here. The Python test
is an isolated model of the alternative internal transaction, not a filesystem
or Windows qualification.

## Two different promises

* A fixed public `.md` pathname is atomically swapped **only if** its directory
  entry is still the exact consented file; there is never a missing-file window
  or a period where an unconsented file was replaced. Preserve old verified bytes.
  This requires a documented replacement primitive that consumes expected target
  identity, or equivalent documented namespace exclusion that does not prevent
  the application's own atomic replace.
* In the application, a stable logical export ID selects an immutable
  generation. A single transaction can conditionally switch the selector and
  preserve all prior revisions, without overwriting externally exported files.

These are not equivalent. A suffix copy is not a same-path overwrite; versioning
inside the app does not update the copy in Explorer.

## Why external replacement remains disabled

Windows `ReplaceFileW` is name-based; no expected file ID, unsupported
`REPLACEFILE_WRITE_THROUGH`, and documented partial-error states. Holding a
verified target handle with share-delete denies no competing delete; holding it
without share-delete and then releasing it before replacement reopens the gap.
The POSIX replacement flag explicitly permits replacement of targets with
existing handles. Source handle and relative destination name can pin the staged
file and parent, not the current destination occupant. File identity/digest
checks before or after and a backup cannot provide atomic conditional commit.
Moving the old file aside first creates a visible missing-name window and
restoration cannot commandeer that name if someone else reused it. TxF is not
a suitable new product dependency given Microsoft's availability warning.

Primary sources: [ReplaceFileW](https://learn.microsoft.com/en-us/windows/win32/api/winbase/nf-winbase-replacefilew),
[FILE_RENAME_INFORMATION](https://learn.microsoft.com/en-us/windows-hardware/drivers/ddi/ntifs/ns-ntifs-_file_rename_information),
[TxF](https://learn.microsoft.com/en-us/windows/win32/fileio/transactional-ntfs-portal).

## Preconditions for any external-path experimental implementation

Keep normal export no-overwrite and never fall back to blind replacement.
Require a qualifying primitive first. Treat pinned local NTFS as necessary,
not sufficient. Bind explicit one-shot consent to export ID, old revision,
target volume ID + parent ID + opaque file ID, approved old byte length/hash,
new revision and new byte length/hash. Revalidation and publication must fail
closed on missing, changed, reparse/link, unowned, remote/sync/unqualified,
unreadable or ambiguous state, stale revision, or conflicting active operation.
No extension/name/digest presumptions qualify an old file as app-owned. Keep
source handle and parent pinned through qualified commit, and bind old file
identity during commit, not only preflight.

The durable DB must already contain the new approved content and the matching
revision/dictionary when the public file becomes visible. A pending journal
entry must preserve a verified recoverable old payload before any publication.
A post-publication status cannot substitute for preserving the producing
revision before publication. Keep plaintext only in the user's export and
qualified staging if required, never in the journal. Before any cleanup,
reinspect identity and content and clean only objects positively bound to this
operation. Logs use phase and opaque identifiers, never contents.

| Observed state on recovery | Permitted action |
| --- | --- |
| Verified original target still present | Retain it; mark not applied; clean only positively identified stage objects, never automatically retry replacement. |
| Verified new target present and exact new durable DB revision | Mark observed publication; preserve matched old revision. |
| Different identity, digest, or missing target; stage and backup damaged; any contradiction | Preserve everything; do not write, delete, rename, or restore over target; require manual review, offer separately named verified recovery if possible. |

Do not treat an interrupted response as proof that no filesystem change occurred.
Report observational recovery as such, not as proof of atomic conditional commit.

## Qualification if and only if a documented conditional primitive is found

Run on native Windows 11 x64, pinned local NTFS, non-admin, initially synthetic
only. Exercise crash before/after each durable state boundary by process kill,
and true power interruption in a disposable VM with documented storage
semantics; process kill alone is not a power-loss test. Exercise concurrent
file viewers/writers, expired consent and revision rollback, reparse/hardlink
and remote/adversarial-input refusal, busy/read-only/access denial, file-ID
and hash mismatch, disk-full/I/O errors, stage and journal corruption.
Assert prior revision restore remains byte-exact, no unexpected file ever
modified, no absent-path window, no incomplete final bytes, provenance/audit
link persists, no automatic recovery on contradictory state. Separate API
contract proof from finite empirical evidence.

## Alternative: only logical replacement

Keep the approved bytes as a bounded DPAPI-protected envelope associated with
the exact restoration revision, plus an immutable logical generation record
and a current pointer in the same existing case database. Insert generation
and conditionally update the pointer in a single transaction using expected
old generation, then commit. Stale consent rolls back. Preserve old history.
Keep plaintext outside secured storage only on explicit no-overwrite export.
Validate actual SQLite configured durability, not defaults; a `WAL/FULL`
model is illustrative, not a migration directive. Check [SQLite durable
commit assumptions](https://www.sqlite.org/atomiccommit.html) and
[synchronous modes](https://www.sqlite.org/pragma.html#pragma_synchronous).
