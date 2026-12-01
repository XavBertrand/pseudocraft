# M4E TXT baseline

The four files in [the fixture directory](../../tests/fixtures/m4e) are byte-for-byte copies of the supplied A/B inputs and anonymized captures. The comparative audit used PseudoCraft `4ef627b` and ASR_jetson `575a322`. The capture package, model spans, case seed and dictionary revisions were unavailable. Results below characterize the supplied outputs.

Run the frozen checks with `cargo test --locked -p anonym-core --test m4e_baseline --test m4e_money`. The tests pin the four SHA-256 digests and compare explicit source and output anchors.

| Measure | Observed baseline |
| --- | --- |
| Known sensitive mention coverage | 12/19 fully replaced in the first two explicit alias lists in A, lines 738–759. These cover 186/253 annotated source code points. |
| Residual sensitive text | 7/19 mentions retained in full, accounting for 67/253 annotated source code points. No partially retained mention in this sample. |
| Structure | 826/826 and 189/189 CRLF separators retained in A and B, respectively, and blank-line positions agree. A retains 31/31 numbered Markdown heading prefixes. B retains 9/10, with `## 5.` emitted as `## 204.`. B also loses the leading cabinet role label on line 3. |
| Monetary literals | 24/24 in A and 13/13 in B, comparing the original test's normalized value-and-unit multisets. |
| Identity | 2/4 reviewed cross-document pairs have the same replacement after trimming exterior whitespace. The long client name and lawyer agree. Both cabinet comparisons disagree. Within A, 1/3 sampled titled surname occurrences uses the corresponding full form's generated surname. |
| Repeated components | A emits `Distribution Distribution` in the cabinet name and `Bérard Bérard` in the long client name. |

The mention sample includes every listed alias for the two selected people. It excludes titles and exterior whitespace. The oracle compares line-local sensitive surfaces with the known emitted slice, classifies unchanged surfaces and surviving original tokens, and counts source Unicode code points including internal punctuation and spaces. These are sample-level output measures. A substitution establishes that the sampled original surface disappeared at that position. Detection precision, corpus-wide recall and restoration of the saved captures require additional annotations or runtime evidence.

The live engine regressions in [txt.rs](../../crates/anonym-core/tests/txt.rs) use a fixed session seed and injected model spans through the production detection, assignment, rewrite and restoration path. Run them with `cargo test --locked -p anonym-core --test txt`. The two targeted tests were run on the audited engine and reproduced structure corruption and repeated components. Their assertions describe the corrected outcome. The frozen observations above remain applicable to the original captures after the fixes.

## Implemented corrections

- M4E.2A protects numbered heading prefixes, recognized field and speaker labels, and monetary literals in original UTF-8 coordinates. Automatic candidates and propagation cannot replace a protected range. The explicit cabinet role can be removed from a covering organization prediction so its value remains detectable. Reviewed manual selections retain their existing behavior.
- M4E.2B emits each generated component once and keeps literal bytes outside the selected span. Within the span, tabs, line breaks and non-ASCII whitespace take priority over ordinary spaces. If the replacement has fewer gaps than the source has structural separators, surplus separators share the last gap, or follow a single component. The dictionary reserves and verifies the entire emitted string, including those separators. Existing dictionary assignments retain the spelling originally emitted.

The frozen captures still show their original defects. M4E.2C addresses the invalid IBAN in the live workflow. Recovery of missed short forms is measured in M4E.4. M4E.5 adds revision-aware alias seeding. [M4E.4 report](M4E.4-contextual-aliases.md) · [M4E.5 report](M4E.5-cross-document.md) Fresh Windows package captures are part of the open release qualification.

Validation passed on Linux with 44 core and service tests, including the monetary and alias regressions. Two service benchmarks were skipped. All three native TXT tests passed with the pinned GLiNER model and ONNX Runtime 1.24.3.

### M4E.2C dictionary compatibility

Snapshots with ordinary keys continue to use version 1. A snapshot with a single-component key followed by structural whitespace is written as version 2. Readers accept that exact key shape under version 1 as well, because M4E.2B wrote it under that version. The stored suffix must match the source's structural whitespace byte for byte. Unknown versions fail closed. Existing protected revisions and their digests are retained. The next additive revision containing an extended key uses version 2. Builds that only recognize version 1 reject those new revisions, so restoring them requires an updated build.


### M4E.2C structured identifier review

An injected model prediction reproduces the invalid IBAN at line 145 of frozen document B. The rule and model paths share IBAN validation. Both check structure and mod 97, including French field widths. International values receive the generic IBAN format and checksum checks. Country-specific lengths beyond France and account existence are outside this validation.

The model can yield a normal substitution, a pending identifier or a rejected prediction. The review also covers credible malformed phone numbers, emails, card numbers, bank accounts, registration numbers and passports. Card validation uses Luhn, and a bare account-like number requires a decision when the account cue is missing. Rankings and aliases still apply to normal candidates. Protected ordinals, labels and monetary literals retain their original bytes.

The desktop requires a separate choice for each pending identifier. Keeping a value leaves its source bytes in the document. Substituting it creates an exact reversible mapping for the source slice. Overlapping automatic suggestions are withheld while the identifier is pending. A reviewer can keep the flagged value and use a manual selection to replace a narrower or differently categorized passage. Pending identifiers block core rewrite, service preview and publication.

M4E.2C validation passed 48 core and service tests, 3 native TXT tests with the pinned model and runtime, 31 desktop tests, the frontend build and a Windows GNU cross-check of the Tauri app and its tests. The two service benchmarks were skipped. Native Windows package and DPAPI execution remain part of the release gate.

### M4E.3A span arbitration

The core considers a wider model span ahead of an already selected fragment when the two candidates belong to the same category and independent evidence supports the boundary. Evidence includes a separate high-confidence occurrence, a bounded titled person name, or a bounded organization with a legal suffix. Crossing spans retain provenance and confidence ordering. Structured identifiers take priority over model names. A coordinated person candidate cannot mask several people as one. Existing constituent predictions remain eligible.

### M4E.3B person identities

Full person variants are linked after arbitration and before pseudonym allocation. The comparison preserves ordered name tokens and folds case, Unicode composition, apostrophe forms, internal hyphen versus space, and accents. An accepted high-confidence named occurrence must corroborate the group. Multiple accent-bearing spellings or conflicting titles block automatic linking. Removing a middle name also requires an explicit same-person cue and exactly two eligible owners for that given name and surname. Shared surnames, token subsets and former names without corroboration remain separate review entries.

Compound surname ownership includes recognized particles. Already detected titled compound forms can reuse the surname of a uniquely supported full identity. Recovery of additional missed compound short forms remains deferred. Exact source variants retain separate reverse entries. If their rendered strings collide, the allocator keeps the generated name components and reserves a distinct disambiguator. Prior exact assignments take precedence, so historical revisions keep their original keys and restoration behavior.

### M4E.3C organization identities and allocation

After arbitration, independently detected organization forms can share a base when their ordered name tokens agree after folding case, Unicode composition, separators and the corresponding `&` and `et` forms. Name-token subsets remain distinct. An observed legal form can corroborate an otherwise matching bare name. Competing legal forms block automatic grouping for that body. An adjacent bounded suffix or uppercase legal prefix can delimit a detected name. Rendering copies the original legal form and its separators verbatim. Existing dictionary assignments retain the bytes they originally emitted.

Prior dictionaries remain authoritative for exact keys. If the current document corroborates a group with one known historical base, new variants in that group reuse it. If several historical bases compete, creating another linked key stops before publication and the review stays editable. The snapshot format and immutable revision contract are unchanged. Homonyms, unexplained name changes, and variants with missing token boundaries still require separate evidence. Identity grouping reads the current document and is limited to accepted spans and the pre-existing propagation rules. It does not import historical aliases into detection.

### Live M4E.3 comparison

Run the count-only [live harness](../../crates/anonym-core/examples/m4e_identity.rs) with the pinned GLiNER ONNX model and ONNX Runtime 1.24.3.

```sh
cargo run --locked --release -p anonym-core --features native --example m4e_identity -- "$PSEUDOCRAFT_MODEL_DIR" "$PSEUDOCRAFT_RUNTIME"
```

The controlled before run uses the same harness against `ebbe672`. Both runs process frozen inputs A then B in one session with seed `0x31` repeated across 32 bytes. The harness explicitly keeps the two flagged identifiers in each input. It measures the same 19 sensitive ranges and seven identity pairs as the frozen sample, plus eight non-sensitive anchors. Live coverage uses accepted source ranges after review and verifies byte-exact restoration. Frozen coverage uses the observed text differences. For live identity pairs, an anchor is evaluable only if both exact ranges are replaced. This conservative comparison excludes boundary disagreements from the evaluable count.

| Metric | Frozen captures | Controlled M4E.2C | Live M4E.3 |
| --- | ---: | ---: | ---: |
| Sensitive code points covered | 186/253 | 186/253 | 186/253 |
| Residual sensitive code points | 67 | 67 | 67 |
| Completely residual mentions | 7/19 | 7/19 | 7/19 |
| Partially covered mentions | 0/19 | 0/19 | 0/19 |
| Incorrect substitutions on negative anchors | 3/8 | 1/8 | 0/8 |
| Titled surname consistency | 1/3 | 1/3 | 2/3 |
| Cross-document exact-form consistency | 2/4 | 3/3 evaluable | 3/3 evaluable |

The fourth live cross-document pair has a boundary disagreement. Both live runs restored A and B exactly. Substitution counts changed from 351 to 351 in A and from 79 to 80 in B. These selected anchors characterize specific regressions. Corpus-wide precision, recall and identity consistency require broader annotation.

Validation also passed 57 core and service tests, 3 native TXT tests with the pinned assets, 31 desktop tests, the production frontend build, and the Windows GNU Tauri cross-check. Two service benchmarks were skipped. Native Windows package and DPAPI execution remain open.


### Live M4E.4 comparison

Using the pinned model and the same 19 annotations, M4E.4 covered 253/253 sensitive code points compared with 186/253 in the fresh M4E.3 run. All seven residual mentions were replaced at their exact source ranges. Negative anchors remained at 0/8 incorrect substitutions. Titled-surname consistency reached 3/3 and cross-document exact-form consistency remained 3/3 among the evaluable pairs. Both outputs restored byte for byte. The per-mention audit and review counts are recorded with the validation results. [M4E.4 report](M4E.4-contextual-aliases.md)
