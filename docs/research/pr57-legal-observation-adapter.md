# Trusted evidence adapter: separate from V1/V2 and PR #57

Status: prototype of the offline evidence observer; **not a native execution, a gate, or a qualification**. Based on exact develop `ff0e9c078e79e58de6bb948bbc65be653e265c32`. No workflow, oracle, thresholds or product changes. Use only public synthetic datasets in this repository.

## Why old receipts do not answer occurrence-by-occurrence non-regression

The existing [V1 evaluator](../../benchmarks/legal-fr-acceptance/native_acceptance.rs) and [V2 evaluator](../../benchmarks/legal-fr-acceptance-v2/native_acceptance.rs) privately derive coverage from actual source/write ranges (V2 also owner consistency from exact span/category and reopened dictionary), then serialize **aggregates** into the report: complete/partial sensitive counts, critical counts, invariant contacts, identity pair counts. The V2 owner function explicitly says only aggregates may leave. Neither coverage counts nor identity totals are invertible: loss of critical A and gain of B can keep a total fixed. The native UI and REG-04 receipts are separate evidence and cannot backfill occurrence outcomes for both revisions. A blocked or infrastructure-incomplete scenario has no export observation; the initialized `exported:false, restored_exact:false` values alone are not verified failures.

The connector exposes digest metadata for legacy V1 run 50234473298 (candidate artifact 17200542586; develop 17200746507), and V2 run 50234473263 (candidate artifact 17200596131; develop 17200167824). The helper authenticates a supplied ZIP fingerprint, report SHA, exact reported commit, suite and expected scenario set, never fabricates per-occurrence data. Receipt download was observed on GitHub; payload schema was determined from the pinned writer source, not a reconstruction from percentages. No claim is made that legacy artifacts qualify as paired evidence.

## New minimum evidence

`Oracle` builds deterministic opaque keys solely from trusted suite/scenario/source SHA and UTF-8 endpoints, category and stage; source/Gold bytes are validated privately against depositor pins. Identity V2 keys compare only certain same-category owners, separately from protection; ambiguous/unavailable ownership is not imputed. V1 alias-only evidence is not promoted to holder identity. No surface, address, alias or dictionary token leaves the process. Reordering sealed Gold rows leaves assertion keys stable.

The trusted caller must acquire the real plan and export write map, verify stage/format/hash through its own evaluator, and supply actual verified ranges plus transient owner tokens backed by exact written range, category, and reopened dictionary. Plans, actual exports, restoration and genuine native Windows/UI/REG-04 are separate. A passed stage with missing owner evidence withholds the scoreable receipt; a verified unreached stage is represented distinctly. Structural coverage uses the union of validated source intervals; invariant contact is any intersection. The helper does not establish trusted stage execution, compare timing, count UI actions, authorize exports, or import old aggregate rows as evidence. Neutral equivalence needs separate proof and is never derived here.

Run synthetic tests only: `cd benchmarks/legal-observational && python3 -B -m unittest -v test_observation_adapter`.

