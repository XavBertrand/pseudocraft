# P1 — Local native observation evidence

This is observation only. The existing queried labels, thresholds, models,
native admissions, reconciliation, business conversion, reviews, masks and
guarded export paths are unchanged. Qwen's enabled/disabled mode is independent.

A NeMo result carries a bounded typed ledger to the Rust DetectionReport via
NemoOutput. Each row references the existing detector result and observation,
with half-open UTF-8 byte positions in the canonical, BOM-free accepted text,
proposed and effective labels, original score (if any), source kind and
instance, admission route/reason/status, and reconciliation outcome. Score
domains are source kind plus instance, not a common probability scale;
a fallback row's raw score is not a subsequently validated score.
Reclassification and dropped observations are retained. The labels of
same-span alternatives remain distinct, and rows admitted by different
sources can reference the same coalesced winner. “Published” means present in
the **native final-entity result**, not selected for pseudonymization or
present in an exported document.

The ledger uses the already-produced seed/regex/augmentation observations,
admission results and actual reconciled lineage. It does not rerun
reconciliation or inference. It cannot provide subthreshold observations,
pre-window-deduplication hypotheses, failed regex matches, failed augmentation
anchors, external knowledge, or missed entities. A malformed native trace or
more than 8,192 rows omits the entire optional ledger with an explicit reason;
analysis decisions remain unchanged. No raw values, text, prompts, model
responses or hashes of raw case surfaces are put in this ledger.

No frontend, log, document, default serialized report, or network DTO exposes
the ledger. The existing protected review envelope, with its case, operation,
source and revision binding, is its only persistent representation. Older
snapshots remain readable without observations. If metadata would exceed the
existing snapshot size bound, serialization retries without it; a small
omission marker is retained when it fits. No new storage or privilege is
introduced. Old binaries are not guaranteed to read newly written snapshots.

The current entry point for future local deterministic measurement is
DetectionReport::nemo_native_evidence(). The ledger must not be used by a
decision path until separately qualified. Run standard formatting/lint and
the core and service Rust tests; the existing real synthetic no-Qwen smoke
also checks that pinned GLiNER2 produces a ledger without requiring Qwen.
