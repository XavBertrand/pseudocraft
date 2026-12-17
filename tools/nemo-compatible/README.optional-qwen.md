# NeMo with Qwen disabled explicitly

In **Options → Modèles locaux → Moteur de détection**, select NeMo and uncheck
**Activer la validation et la recherche complémentaire avec Qwen**. It applies
to future analyses. Older settings that lack this field retain Qwen enabled.
The chosen model and prompt remain selected when Qwen is turned back on.

The deterministic mode runs the pinned GLiNER2 graphs, built-in regexes and
common label/reconciliation policy without opening Qwen weights, building a
prompt or starting the CPU model/CUDA worker. An unvalidated observation gets
`fallback_protected` / `llm_disabled_review`, not a simulated Keep. Mapped
fallback-only entities require an explicit review unless already handled by
an independent protection; ordinary NeMo identity cases remain reviewable.
Independent critical rules and the export guard are unchanged. Qwen errors
when enabled are **not** an opt-out or successful analysis.

On synthetic/public data only, the native harness accepts paired modes:

```bash
cargo run --locked --release --manifest-path tools/nemo-compatible/rust/Cargo.toml -- \
  nemo-no-llm "$DATASET_JSON" no-llm.json "$TOKENIZER" "$GRAPH_DIR" "$ORT_LIBRARY"

cargo run --locked --release --manifest-path tools/nemo-compatible/rust/Cargo.toml -- \
  nemo-native-llm "$DATASET_JSON" with-llm.json "$TOKENIZER" "$GRAPH_DIR" "$ORT_LIBRARY" "$LOOPBACK_PORT"
```

Use the same inputs, weights, threads and machine for both arms. The second
command uses the existing loopback Qwen provider and reference prompt (not
the embedded Windows runtime); it is for targeted native-pipeline evaluation,
not end-to-end export or Windows performance qualification. No provider is
connected in the first command. Both emit mode, validated/augmented call
counts, elapsed time, final entities and local per-stage evidence. No
annotations, product guards, models or thresholds are changed. Keep reports
containing source offsets/values private. There are no synthetic human
decisions. Use independent annotations and actual guarded review/export for
leaks, wrong masks, identities and effort; counts in these detector reports
do not establish protection.
