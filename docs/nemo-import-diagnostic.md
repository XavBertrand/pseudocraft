# NeMo import diagnosis (no behavior change)

A failed NeMo analysis still does not create a review, expose an earlier
review, switch engines, or permit an export. No timeouts, thresholds, regex,
schema, admission, reconciliation, guard or model behavior changes.

The existing local invocation can return `nemo_failure` only with an
allow-listed diagnostic, scoped to the current import job, engine generation,
selection and revision. The payload is a phase enum, a reason enum and
optional numeric progress counters; it has no source, path, value, excerpt,
label, prompt, LLM response, offset, token or identifier. Nothing is written
to a log, persistent store or the network by the diagnostic. Cancellation,
stale selection/revision and model-unavailable handling keep their existing
contracts. Review preparation errors only improve the displayed diagnosis
if the completed draft is NeMo and the original error is a general processing
or integrity failure.

A detector progress count such as 122/122 reports the last completed
GLiNER2 window, not the end of the analysis. In particular:

- `regex_timed_out` and `regex_match_limit` identify failures in the local
  deterministic rules, which can run after detection and without Qwen.
- `candidate_contract` is a typed N6 candidate materialization/reconciliation
  error, not proof of an overlap.
- Older builds emitted `independent_rule_overlap` for several distinct
  fail-closed conflicts at product mapping. The first unresolved conflict now
  reports a pending independent review (`independent_rule_review_pending`),
  reserved content (`independent_rule_preserved_content`), absence of a
  verified mandatory mask (`independent_rule_unverified`), or a split with
  no safe restoration boundary (`independent_rule_unsafe_boundary`). The
  displayed progress is an entity count, not a byte offset.
- A conflict with an optional automatic rule can be routed to review: linked
  overlaps are grouped by their exact source spans, mandatory independent masks
  remain separate, and the remaining portions require explicit neutral masking.
  The original native entities and rule observations are not changed. Protected
  content, unsafe boundaries and unresolved independent reviews remain blocked.
  When grouping would remove a Person anchor, the existing name search must
  prove there can be no lost protection outside mandatory masks or preserved
  content; otherwise the import stops with `independent_rule_guard_anchor`.
  No additional identifying information is included in this diagnostic.
- `utf8_span`, `final_entity_contract`, or `review_preparation` are different
  paths. A generic `native_pipeline` is reported honestly if the reason is
  not distinguished. A `post_detection` phase through that path only means
  the detector reported all windows complete; it does not identify a rule.
- Context, time or response errors from optional local Qwen remain separate.
  They cannot occur when Qwen is explicitly disabled.

This is evidence plumbing, not a diagnosis of a particular previous import.
No follow-up real-document replay should be inferred from this change.
