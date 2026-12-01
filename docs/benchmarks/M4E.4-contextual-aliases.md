# M4E.4 contextual recovery

## Residual characterization at M4E.3

The live harness ran the frozen synthetic documents A and B against `483b138` with the checked-in model manifest, the verified GLiNER ONNX assets and Linux ONNX Runtime 1.24.3. It reproduced 186/253 covered code points, 7 fully residual mentions, 0/8 incorrect substitutions on sampled anchors, 2/3 titled-surname pairs and 3/3 evaluable cross-document exact-form pairs. The model overlap trace records labels and offsets relative to the unchanged annotations. The production request returned no overlapping span for any of the seven, so span refinement alone could not recover them.

| A line | Annotated surface | Code points | M4E.3 propagation gap | M4E.4 result |
| --- | --- | ---: | --- | --- |
| 741 | `MOREAU-DUPONT Émilie` | 20 | No surname-first alias generated. | Exact surname-first alias within the corroborated list. |
| 742 | `MOREAU-DUPONT` | 13 | The long and short full names made competing surname claims. M4E.3 discarded the alias before matching the titled occurrence. | Exact titled compound surname, with the title preserved. |
| 746 | `Emilie M.` | 9 | Only initial-plus-surname was generated. | Exact given name plus surname initial within the corroborated list. |
| 747 | `Émilie` | 6 | No given-name alias generated. Other full names with the same given name make global replacement unsafe. | Exact given name linked within the list. Other same-given-name evidence still blocks an unqualified link. |
| 748 | `EMD` | 3 | No person-initialism claim generated from an explicit alias list. | Exact initialism within the list. |
| 758 | `Jean-Baptiste` | 13 | No compound given-name alias generated. | Exact hyphenated given name within the list. |
| 759 | `JBL` | 3 | No person-initialism claim generated from an explicit alias list. | Exact initialism within the list. |

The deterministic regressions introduce equivalent synthetic forms, an incomplete multi-initial model span and contextual organization aliases. All three targeted tests failed on M4E.3 while requiring the expected exact source ranges, shared bases and reversible keys.

## ASR_jetson comparison

At audited revision `575a322`, the ASR transformer backend supplements inference with French title and role patterns, filters common-noun contexts, and consolidates some spellings with RapidFuzz compact, partial and token-order scores. The meeting report also derives first-name aliases for contextual restoration. PseudoCraft uses the useful structural cues with bounded exact variant generation and explicit owner checks. Similarity scores and report-side restoration do not establish reversible source identity. The reference was inspected read-only. [M4E baseline](M4E-txt-baseline.md)

## Recovery and review

The existing propagation matcher derives bounded spelling and punctuation variants from accepted document-local identities. A strong full-name witness can establish a claim. Weaker named evidence can block it. Titled and field-qualified surnames, exact initials with a corroborated surname, and standalone entries in an explicit alias list supply different evidence. Given names require that list, an explicit given-name field, or a bounded direct address. An explicit alias list can corroborate an omitted middle name when exactly two variants qualify, the titles agree, and the people are not separately coordinated. Person initialisms and shortened surname components require a corroborated list entry.

The same matcher recovers organization stems with an organizational role cue or an explicit alias entry. Declared short names must be an exact prefix of the observed name. Legal-name variants reuse an observed legal form and the observed body or its bounded separator variant. The emitted legal prefix or suffix retains its original spelling and separators. Declared acronyms require uppercase, a unique current owner, and an eligible boundary. Competing organizations, unrelated model candidates, and protected ranges constrain recovery.

Credible ambiguous person or organization spans use the existing mandatory review queue. They block publication until the reviewer makes an explicit choice. A substitute choice on a repeated unresolved surface cannot silently assign both occurrences to one identity. Exact aliases retain individual reverse keys even when they share generated components. Snapshot version 3 records the owner of linked exact keys and prevents conflicting reassignment. Versions 1 and 2 retain their serialization and can still be read and restored. A new revision with stored alias owners requires an M4E.4-aware reader. Alias discovery consults the current document only. Previously saved keys are consulted during allocation to preserve existing exact mappings and detect conflicts.

## Controlled comparison

The final harness ran M4E.3 from an isolated build of `483b138` and M4E.4 against the same pinned CPU model and Linux runtime. Both runs processed A and then B in one session with the original fixed seed. The harness kept all explicitly flagged values literal and measured the unchanged 19 annotations and eight negative anchors. It verified restoration for both documents before saving the fresh synthetic outputs to separate directories.

Run the [live harness](../../crates/anonym-core/examples/m4e_identity.rs) with the pinned asset directory and runtime. Supply an existing empty output directory to retain the two fresh captures. Omit the directory for metrics alone. For an M4E.3 rerun, copy this harness into an isolated checkout of `483b138` and use a separate Cargo target directory.

```sh
cargo run --locked --release -p anonym-core --features native --example m4e_identity -- "$PSEUDOCRAFT_MODEL_DIR" "$PSEUDOCRAFT_RUNTIME" "$OUTPUT_DIR"
```

| Metric | M4E.3 | M4E.4 |
| --- | ---: | ---: |
| Sensitive code points covered | 186/253 | 253/253 |
| Residual sensitive code points | 67 | 0 |
| Fully covered / partially covered / missed mentions | 12 / 0 / 7 | 19 / 0 / 0 |
| Incorrect substitutions on negative anchors | 0/8 | 0/8 |
| Titled-surname consistency | 2/3 | 3/3 |
| Cross-document exact-form consistency | 3/3 evaluable | 3/3 evaluable |
| Byte-exact restoration | A and B | A and B |

All seven recovered mentions use the exact annotated source span. The fourth cross-document pair still has a boundary disagreement. Outside the scored annotations, the final run kept 23 A alias spans and one B alias span literal after explicit review decisions. The two structured identifier decisions per document remained the same. Total substitutions were 364 in A and 79 in B, compared with 351 and 80 at M4E.3. The four frozen files retained their pinned hashes. The fresh A and B outputs retained all 24 and 13 normalized euro literals, all 31 and 10 numbered Markdown heading prefixes, and all 826 and 189 CRLF separators and blank-line positions.

The fixed annotations cover selected person aliases and negative anchors. Organization recovery is verified by deterministic tests. Corpus-wide precision, recall and identity collisions among unseen or differently formatted names remain unmeasured.

## Validation

- Linux deterministic core and service suites passed 68 tests, including the frozen fixture digests, protected ranges and euro literals, shared names, coordination, explicit review gating, persisted alias ownership, and historical restoration. Two service performance benchmarks were skipped.
- All three native TXT tests passed on Linux and on the Windows host with pinned GLiNER ONNX assets and the respective pinned runtime 1.24.3.
- All 19 Windows service tests passed, including DPAPI reopen across processes and publication and restoration of linked alias keys. The same two service performance tests were skipped.
- The desktop suite passed 31 frontend tests, the production build and the Tauri version check. All eight Windows GNU desktop tests passed on the Windows host, including offline pinned cache installation and durable TXT review and export.
- Rust formatting and Clippy passed. Exact-package qualification and interactive Windows WebView acceptance remain open.
