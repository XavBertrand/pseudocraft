# C11: reconciliation of the review map

The native diagnostic's `frontend_group_projection` is optional and its own
schema is version 2. It is an aggregate snapshot of the editor, not evidence
of Rust acceptance and not itself used by the guard. No source ranges,
candidate IDs, pseudonyms, or raw text enter this field.

- `exclusive_by_span` partitions the union of native proposal spans by the
  highest-level outcome: actionable through at least one group, group veto,
  member veto, UI filter, or insufficient remaining eligible members.
- `cumulative_by_span` counts all applicable reasons, including across
  competing proposals. Its sum need not equal the count of distinct spans.
- `current_pending_workload` partitions current pending work into spans
  covered by an available group, proposed but unavailable, and never
  proposed. Selection and overlap columns characterize the groups, not
  independent decisions. This compartment is omitted (JSON null) after
  preview approval; the editor is no longer active.
- Successful alias preparation and confirmation remain separate Rust
  operations. Scope counts do not measure verified confirmations, mouse
  actions, context reading, or restoration.

For ambiguous individual review the arrow-area decision panel shows all
provided compatible owners, along with pseudonyms, saved status and the
source excerpt; there is no preselected owner. Incompatible suggestions
cannot be linked. Multiple supplied candidates never activate surface-based
"apply to all" (identical candidate sets are not disambiguation). Selecting
one owner only resolves the selected occurrence; other members remain
protected and pending. Explicit partitions are rendered only if supported
by actual Rust group proposals, not inferred from absence of candidates or
constructed from annotations.

The historical aggregate alone cannot give the breakdown of the historical excluded
proposed spans or establish the candidate assignments. Re-open the exact
revision locally and obtain a fresh aggregate from the editing view, using
the same frozen inputs where possible, before comparing the numbers.
