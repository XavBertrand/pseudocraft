# M2B PII detection quality assessment and optimization

Planned. Start from the M2 direct `ort` baseline, pinned GLiNER checkpoint and four CPU threads. Use the [M2 evaluation and local assets](../benchmarks/M2-gliner-evaluation.md#local-model-assets) and keep the Python reference read-only.

- [ ] Build a larger annotated synthetic French legal corpus with a tuning set and an independent holdout. Define sensitive-character and exact-span scoring, category support and acceptance tolerances before tuning.
- [ ] Verify broader Python parity for tensors, decisions near thresholds, and encoder and chunk limits.
- [ ] Measure exact-span precision and recall per category and sensitive-character coverage. Analyze false negatives, false positives, boundary errors and category errors.
- [ ] Tune confidence thresholds and GLiNER labels on the tuning set. Freeze the configuration before evaluating the holdout. Compare it with the M2 baseline and record remaining gaps.
- [ ] Recommend deterministic rules for M3 based on recurring misses, including where rules could add false positives.
- [ ] Review holdout results, configuration and rule recommendations before opening M3.
