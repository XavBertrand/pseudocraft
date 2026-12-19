# Grouped review · isolated prototype

Frozen engine base for U1: exact-A commit 31bee2d209cce34dd4d228e4c9a1f1871e316e8d.
Default build and default launch are U0. The independent research build uses
`--features s2-portable,research-grouped-review` and launch environment
`PSEUDOCRAFT_RESEARCH_GROUPS=A` for U1. U2 adds A5 organization hypotheses with explicit human confirmation and
read-only documentary person variants. Build the Windows qualification app
with the additional `research-grouped-fixture` feature for the two pinned
synthetic fixtures; use `PSEUDOCRAFT_RESEARCH_GROUPS=A5` for U2.

The normal ReviewWorkspace retains the in-product IdentityMap and document viewer.
Candidate cards add one open action to read context across all members, without
per-mention queries. The proposed alias is staged when a card opens; nothing is
confirmed automatically. Select/deselect, direct source navigation, explicit
confirmation, detached second candidate, and existing undo/correction are available.
Unknown/blocked rows remain in the original review and can be handled through
existing per-occurrence controls; they are never excluded by the candidate panel.

The native command rederives candidates from the prepared draft, checks case
selection, operation token, precise member subset, uniqueness, declared
contradictions, retained eligibility, and preview scope. A confirmed candidate
updates only the React edit proposal. Normal native preparation/approval
validates the entire edit set and native export remains a separate operation.
No category/threshold/N0 change, no B2, no automatic fusion, no guard bypass.

UI test counts are not user study timing. Browser/jsdom does not prove WebView2,
DPAPI restart, or actual visible viewport behavior. These must be checked
separately by the synthetic native Windows harness before interpreting any
gesture or latency gains.
