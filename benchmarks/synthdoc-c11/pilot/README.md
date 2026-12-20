# Local paired C11 replay

This is **research tooling**, not a new inference route, diagnostic upload,
distribution, or approval of the product. A private document, decoded
capture, dictionary, annotation, and review trace must stay in the local
environment. The only potential shareable output is the explicit numerical
summary, subject to the case owner's approval. Keep local evidence outside Git,
a synchronized folder, shell arguments containing actual values, and CI.

## What qualifies as replay input

The production C11 entry collects a coalesced map of the highest-scored decoded
observation for each exact (scalar start, scalar end, native label). The model
output includes nominal and nonnominal labels. For a strict comparison one
must have that **complete pre-S2 map from the original run**, its source,
dictionary revision (including seed), OCR inputs where relevant, C11 pack,
S2 profile, queries, and scenario provenance. For each stage keep those
inputs read-only and use the exact same original review conditions.

Neither diagnostic JSON is that capture. The detailed trace's "before S2"
stage keeps only nominal roles and may be truncated; postprojection evidence
and the already-decided review basis are downstream. Complete nominal
evidence does not establish a complete native map. Neither a hand-rebuilt
map nor identical aggregate counters establish native observation
equivalence. Use separate method labels for synthetic fixtures, post-S2
ablation, fresh inference (only if separately authorized), and strict replay.

`anonym_core::nemo_replay::c11_archive::replay_c11_before_s2` is available only
when explicitly enabling `nemo-c11,nemo-replay,identity-diagnostics` together.
It accepts the source bytes and an in-memory local archive (no file writer),
the original dictionary session, and its OCR fields. The archive object
contains `schema: 1`, `contract: "c11-decoded-pre-s2-exact-v1"`,
`complete: true`, `source_sha256` for the whole source bytes, `window_count`,
`decoded_unique_rows`, and `rows`. Each row has only `label`, `utf8`,
`chars` (exclusive ends, relative to decoded text without BOM), and `score`.
The controls verify source binding, bounds alignment, original label
vocabulary, finite score range, unique keys, and resource limits. They do
**not** prove where a detached capture came from. That requires an
authenticated original capture and frozen local provenance. Replay calls the
actual C11 finalizer and S2 core with the uncapped functional nominal pool;
it does not rebuild the per-window diagnostic ledger, perform UI actions or
authorize output.

## Local acceptance sequence

1. **Baseline.** Verify exact executable SHA and clean source tree, capture
   provenance, document (including its line endings) and current dictionary
   revision. Stop if strict original capture or equivalent initial settings
   are unavailable. Compare with the observed aggregate, then separately
   verify the established anchor readings and the absence of role ambiguity
   before classifying a mistaken owner as a known attribution error.
2. **Audit.** Recollect numbers and candidate paths. Instrument exclusive
   reasons at the earliest applicable decision point: ineligible category,
   invalid/changing geometry, no qualified role, insufficient local owner
   evidence, contradictory owner (or group scope), fewer than two compatible
   members. Keep cumulative reasons distinct so they cannot double count,
   and retain original pending rows with no outcome as unresolved, not true
   negatives. Do not assign owners using annotation labels.
3. **Subgroups.** Same captured observations and no plan edits when measuring
   initial lines. Record usable groups and which distinct pending rows they
   cover, then perform prescribed choices inside the existing review surface.
4. **Iteration.** Record each standard confirmation and correction as its
   own action, plus occurrences affected and re-evaluations. Stop at stable
   state or flag non-convergence. Rebuild the plan after undo from the same
   immutable starting point and compare protection and mapping.
5. **False positives.** Score actually resolved intervals separately from
   label-only corrections. Maintain sensitive overlaps and original
   independent protections. Classify unsupported distinctions as unknown.

A quality scenario must prescribe confirmed owners, review cases required to
remain unresolved, actual sensitive coverage, exit/export criteria, and
byte-exact restoration after reopen. Keep scoring evidence separate from
the product. Perform actual Windows/WebView2 interactions if labeling them
`observed_windows`: count mouse activations, keyboard activations, deliberate
scrolls/navigations, confirmations, removals, corrections, and undos from
a predefined script. Do not double-count a click plus its semantic event.
Measure any scripted browser separately. No interactions or unobserved
cross-platform gesture counts may be inferred from group membership.
A blocked run cannot prove export/restoration. Record unadjudicated
attributions explicitly rather than silently treating them as correct.

## Comparing the evidence

`compare.py` compares a prefix of the five ordered stage directories:
`baseline`, `audit`, `subgroups`, `iterative`, `false_positives`. Each
contains a local `run.json`, `diagnostic.json` and optional `outcome.json`
from the corresponding run. Bind files at collection time, not retrospectively
to repair a nonmatching stage. The manifest has schema 1, exact clean
`build_sha`, `stage`, `clean_tree: true`,
`entry_point: "c11_raw_before_s2"`, `capture_complete: true`,
`profile: "c11_experimental_s2"`, `qwen: false`, `new_inference: false`,
and SHA-256 fields `source_sha256`, `decoded_capture_sha256`,
`capture_contract_sha256`, `dictionary_sha256`, `scenario_sha256`,
`model_sha256`, `diagnostic_sha256`, and `outcome_sha256` (null if
there is no outcome). The contract fingerprint binds all capture metadata,
configuration, and auxiliary/OCR inputs, not merely a schema version. The
comparator verifies local source, capture, diagnostic, and outcome hashes;
the collection process must bind the other same-environment inputs.
It does not itself run or instrument Windows, nor manufacture a diagnostic
from an unavailable capture.

In the optional outcome, record aggregate `result`, `quality_equivalent`,
`restoration_exact`, `completed_group_confirmations`,
`completed_individual_decisions`, `ui_gestures`, `gesture_evidence`,
`incorrect_attributions`, `attributions_on_must_abstain`,
`unknown_attributions`, and `new_critical_losses`. Unknown results are
null, not zero. Target difference in gestures is reportable only when both
stages have a matched end result and the same observed measurement mode.
The minimum initial actions field instead shows a conditional group
arithmetic bound, not observed gestures, and is omitted for overlapping groups.

Example with intentionally symbolic paths:

```bash
python3 -B benchmarks/synthdoc-c11/pilot/compare.py \
  --source-txt /local/source.txt --decoded-capture /local/capture.json \
  --baseline-observed /local/reference-diagnostic.json \
  --stage-dir /local/baseline --stage-dir /local/audit
```

Qualification using only fictional inputs:

```bash
python3 -B benchmarks/synthdoc-c11/pilot/test_compare.py
cargo test --locked -p anonym-core --lib \
  --features nemo-c11,nemo-replay,identity-diagnostics exact_c11_archive
```
