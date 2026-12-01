# M4E.5 cross-document TXT identities

## Revision and review behavior

Native TXT import loads the expected head of the selected case before inspection. The core feeds that revision's reviewed person and organization mappings to the same detector, contextual matcher and identity resolver used for the current document. A titled surname, a name field, initials with a corroborated surname, an explicit alias list or an organizational role can supply evidence in a document without a complete name seed. A historical surface by itself provides no authority to replace an occurrence. Current model inference remains mandatory.

For complete names, the resolver combines current detections with known full spellings and the existing person and organization rules. It accounts for incompatible accented spellings, coordination, and competing observed legal forms. A bare organization name cannot override a recorded legal form. Ambiguous owners go to mandatory review. Review can keep the occurrence or substitute a fresh exact spelling as an independent value when it can be represented safely. An exact historical assignment cannot represent another owner. Preview and export reject an attempt to reuse such a key for a disputed occurrence.

Each draft carries its case, revision and source digest. The core report also carries a digest of its dictionary state. The service revalidates the scope for preview and export, and the publication transaction checks the expected head again. Inference failure, stale or foreign drafts and unresolved review failures write no revision or artifact. A job that has already committed an export intent follows C01 recovery. Its journal and referenced revision must survive an interrupted file operation.

Accepted variants use the existing pseudonym base and receive distinct reversible keys when needed. Snapshot version 4 records the form of new linked exact surfaces, including full variants. The reader validates the recorded form against the saved base and exact emitted key. The reader accepts versions 1–3 and keeps the serialized historical revisions intact. An additive version 4 revision can include older owner entries that had no recorded form. Existing SQLite schema and current-user DPAPI envelopes are reused. Older builds require an update to open a version 4 revision. Published artifacts reference their producing revision, which remains the authoritative restoration target. [TXT core](../../crates/anonym-core/src/txt.rs) · [Snapshot](../../crates/anonym-core/src/txt/pseudonyms/snapshot.rs) · [Service](../../crates/anonym-service/src/storage/exports.rs) · [C01E](../milestones/C01E-qualification.md)

The ASR_jetson comparison at `575a322` identified useful title and role cues, common-noun filters, and fuzzy grouping in the transformer backend. PseudoCraft applies contextual cues to bounded name variants and requires agreement on the owner before reusing a reversible key. [M4E.4 comparative audit](M4E.4-contextual-aliases.md#asr_jetson-comparison)

## Pinned A/B benchmark

The harness processed A and then B with the original fixed synthetic seed, serialized and reopened the dictionary before inspecting B, and restored both artifacts from the final dictionary. It checked the immediate round trip after each rewrite. All pending spans were explicitly kept literal for the comparison. Linux and native Windows used the checked-in GLiNER graph, tokenizer and configuration, and the platform-specific pinned ONNX Runtime 1.24.3. The graph SHA-256 was `aaa003afb6e272691c58f8ca2e22d0d19de35d073bf903af9efebf1d340f9256`. The two platforms produced byte-identical fresh A/B artifacts and the same metrics. [Frozen baseline and method](M4E-txt-baseline.md) · [M4E.4 results](M4E.4-contextual-aliases.md#controlled-comparison) · [M4E.5 measurements](m4e5/results.json) · [Pinned runtime checksums](../../tools/m2/runtime-assets.json)

| Measure | Frozen captures | M4E.4 live | M4E.5 live |
| --- | ---: | ---: | ---: |
| Sensitive code points covered | 186/253 | 253/253 | 253/253 |
| Previously residual sensitive mentions still literal | 7/7 | 0/7 | 0/7 |
| Incorrect substitutions on sampled ordinary anchors | 3/8 | 0/8 | 0/8 |
| Titled-surname consistency | 1/3 | 3/3 | 3/3 |
| Cross-document exact-form consistency | 2/4 | 3/3 evaluable | 3/3 evaluable |
| Byte-exact restoration | Dictionary unavailable | A and B | A and B |

All 19 annotated mentions were replaced at their exact source ranges. A and B retained 24 and 13 normalized euro literals, 31 and 10 numbered Markdown heading prefixes, 826 and 189 CRLF separators, and all blank-line positions. The four frozen fixtures passed their original SHA-256 assertions. The live M4E.5 run made 364 substitutions in A and 78 in B. M4E.4 made 364 and 79. Both runs kept two structured identifier reviews literal in each document. The counts describe the sampled anchors and the controlled review policy. Corpus-wide precision, recall and behaviour on unseen homonyms remain unmeasured.

| Fresh capture | SHA-256 |
| --- | --- |
| `document_A.anon.txt` | `63f1ec0d7f877813d80a6c47e7f1747b75d42e61acb0d8951533e99d906493be` |
| `document_B.anon.txt` | `7647ec253139e4c5eabbf7508b8fa9a438c0b8df160fb8b1da1880822ee95a4a` |

Run the harness with the verified assets and an existing empty output directory. The captures use new filenames in that directory. Omit the output directory to print the metrics alone. [Harness](../../crates/anonym-core/examples/m4e_identity.rs)

```sh
cargo run --locked --release -p anonym-core --features native --example m4e_identity -- "$PSEUDOCRAFT_MODEL_DIR" "$PSEUDOCRAFT_RUNTIME" "$OUTPUT_DIR"
```

### Fourth cross-document pair

The unevaluable pair is `Valmont & Associés` at A line 824 and B line 10. GLiNER's A span exactly covers the name at score 0.94073. Its B span starts eight UTF-8 bytes earlier and covers `cabinet Valmont & Associés` at score 0.92268. Both selected ranges follow those raw boundaries. In B line 3 the same eight-byte prefix is removed because it is a protected leading role label. On B line 10 the role occurs inside a sentence after `du`. The inline prefix falls outside that protection, and the resulting organization span has a different name signature. The engine restores the wider B span exactly. This boundary and role-preservation issue remains outside the three evaluable exact pairs. [Raw and selected offsets](m4e5/results.json)

### The 24 M4E.4 alias reviews

The rerun of `6865a27` reproduced 23 flagged spans in A and one in B. Each selected span refers to a person in its fixture context. The sensitivity classification is 24 sensitive occurrences, zero legitimate ordinary-text occurrences, and zero occurrences of unresolved sensitivity. The engine still has unresolved **ownership** in these contexts. The audit classifies the occurrences independently of any decision to link them to full names.

| Document and line | Selected span | Classification and contextual evidence |
| --- | --- | --- |
| A 67 | `Moreau` | Sensitive. Titled employee in the discussion of seniority and pay. |
| A 114 | `Émilie` | Sensitive. Sender of the described email. |
| A 114 | `Petit` | Sensitive. Titled recipient of that email. |
| A 128 | `Amélie` | Sensitive. Named collaborator on deployment scheduling. |
| A 132 | `Émilie` | Sensitive. Signature following the email closing. |
| A 134 | `Petit` | Sensitive. Titled respondent for management. |
| A 178 | `Amélie` | Sensitive. Addressee of the quoted greeting. |
| A 178 | `Thomas` | Sensitive. Named colleague who assigned the dossier. |
| A 184 | `Fontaine` | Sensitive. Titled person reporting the service issue. |
| A 234 | `Émilie` | Sensitive. Person who informed the doctor. |
| A 234 | `Marchand` | Sensitive. Doctor named as the recipient of the report. |
| A 339 | `Petit` | Sensitive. Titled person who assigned the evaluation score. |
| A 339 | `Émilie` | Sensitive. Person who received that score. |
| A 345 | `Émilie` | Sensitive. Person who declined to sign without comments. |
| A 363 | `Petit` | Sensitive. Titled person reported to have addressed the witness. |
| A 402 | `Fontaine` | Sensitive. Titled person whose statements are confirmed. |
| A 432 | `Petit` | Sensitive. Titled participant in the attendance list. |
| A 522 | `Émilie` | Sensitive. Person discussing the conditions of a settlement. |
| A 564 | `Caroline` | Sensitive. Named contact to call for an appointment. |
| A 568 | `Émilie` | Sensitive. Named author of the following reply. |
| A 570 | `Amélie` | Sensitive. Named prospective witness. |
| A 580 | `R. Mercier` | Sensitive. Initial and surname in a list of people whose statements must be checked. |
| A 767 | `Sophie` | Sensitive. Explicit alias for the HR director in the list heading. |
| B 183 | `Émilie` | Sensitive. Named attendee at the next appointment. |

M4E.5 retained these 24 and added one separate B review at line 173. The flagged capitalized `Fontaine` follows `Mme` and is a sensitive person occurrence. A contains both the short and middle-name-bearing full Fontaine spellings as competing claims. The lowercase `fontaine de nettoyage` earlier on the same line denotes equipment and remained literal. The additional review accounts for the one fewer automatic substitution in B. The review audit does not change benchmark denominators. [Review spans](m4e5/results.json) · [Synthetic sources](../../tests/fixtures/m4e)

## Validation and release gate

- Linux passed 52 core tests, 20 service tests and all three pinned native TXT tests. These suites cover repeated pseudonym components, protected formatting and dictionary compatibility. Rust formatting and Clippy on the native core and service targets passed. The two service performance benchmarks were skipped.
- Windows x64 GNU test binaries ran on the Windows host, build 26300.10075. All 53 deterministic core, 20 native service, three pinned native TXT and nine desktop tests passed. The native service and desktop tests exercised current-user DPAPI, closed and reopened cases, alias-only B inspection, exact restoration of A and B, historical restoration after an additive revision, stale drafts, case isolation, and failed inference and review operations. The two service performance benchmarks were skipped.
- The frontend Tauri version check, all 31 Vitest tests, the TypeScript check and the Vite production build passed. The first permitted Vitest run hit a timing-sensitive model-status polling assertion. The full rerun passed.
- The implementation is in `1e210b3` and `194bb72`. Current test evidence covers TXT processing on the development host. M4 release acceptance still requires the exact Windows MSVC portable and installer packages, including the interactive WebView2, clipboard, clean-machine offline workflow and second-account DPAPI checks. [Windows acceptance](../milestones/C01E-validation.md) · [M4 gate](../milestones/M4-tasks.md)
