# M4E.4 contextual recovery

## Residual characterization at M4E.3

The live harness ran the frozen synthetic documents A and B against `483b138` with the checked-in model manifest, the verified GLiNER ONNX assets and Linux ONNX Runtime 1.24.3. It reproduced 186/253 covered code points, 7 fully residual mentions, 0/8 incorrect substitutions on sampled anchors, 2/3 titled-surname pairs and 3/3 evaluable cross-document exact-form pairs. The model overlap trace records labels and offsets relative to the unchanged annotations. The production request returned no overlapping span for any of the seven, so span refinement alone could not recover them.

| A line | Annotated surface | Code points | M4E.3 propagation gap |
| --- | --- | ---: | --- |
| 741 | `MOREAU-DUPONT Émilie` | 20 | No surname-first alias generated. |
| 742 | `MOREAU-DUPONT` | 13 | The titled spelling has no model span. The long and short full names can make separate surname claims without ownership evidence from the alias list. |
| 746 | `Emilie M.` | 9 | Only initial-plus-surname was generated. |
| 747 | `Émilie` | 6 | No given-name alias generated. Other full names with the same given name make global replacement unsafe. |
| 748 | `EMD` | 3 | No person-initialism claim generated from an explicit alias list. |
| 758 | `Jean-Baptiste` | 13 | No compound given-name alias generated. |
| 759 | `JBL` | 3 | No person-initialism claim generated from an explicit alias list. |

The deterministic regressions introduce equivalent synthetic forms, an incomplete multi-initial model span and contextual organization aliases. All three targeted tests failed on M4E.3 while requiring the expected exact source ranges, shared bases and reversible keys.

## ASR_jetson comparison

At audited revision `575a322`, the ASR transformer backend supplements inference with French title and role patterns, filters common-noun contexts, and consolidates some spellings with RapidFuzz compact, partial and token-order scores. The meeting report also derives first-name aliases for contextual restoration. PseudoCraft uses the useful structural cues with bounded exact variant generation and explicit owner checks. Similarity scores and report-side restoration do not establish reversible source identity. The reference was inspected read-only. [M4E baseline](M4E-txt-baseline.md)
