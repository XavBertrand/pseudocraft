# M2B detection quality on synthetic French documents

M2B is ready for review. Keep the M2 prompt and uniform **0.55** as the initial GLiNER setting for M3 experiments. The development-selected cutoff of **0.60** with organization **0.55** and location **0.20** matched baseline holdout exact recall at **75.90%** and covered ten fewer sensitive characters. The strongest measured improvement came from structured rules. The combined rules and propagation probe reached **86.96% exact recall** and **94.39% sensitive character coverage** on all holdout targets. M3 remains gated on review.

## Corpus and scoring

The synthetic corpus contains 24 manually marked template families, each expanded into five documents. The 85 development documents contain 470 occurrences across 17 families. The 35 holdout documents contain 230 occurrences across seven different families. Name, organization and identifier pools differ across splits. Families cover employment, litigation, correspondence, settlements, HR, meetings, signatures, tables, long documents, CRLF, decomposed accents, abbreviations and ordinary text with lookalike identifiers. Twenty samples have zero targets. Hand-written markers define the exact UTF-8 byte offsets, and the generator derives those offsets and synthetic field values without running inference. Fixture and selection protocol hashes were recorded before development inference. [Templates](../../tests/fixtures/gliner/m2b/templates.json) · [Development set](../../tests/fixtures/gliner/m2b/dev.json) · [Holdout](../../tests/fixtures/gliner/m2b/holdout.json) · [Freeze manifest](https://github.com/XavBertrand/pseudocraft/blob/04a9f180c3d0b7ffab8f77d5c833211015ca47ce/tools/m2b/frozen.sha256)

- **Exact occurrence.** Document, half-open UTF-8 byte range and canonical category must all agree. Boundary-only recall drops the category condition. Titles and generic roles sit outside person and organization spans unless part of the name. Full annotated addresses include building and locality content. An embedded city is scored within its address. A separate place reference is scored as a location. Birth dates are sensitive in this corpus. Generic template dates and deadlines are excluded.
- **Sensitive character coverage.** Count the union of annotated Unicode code points covered by any emitted span, divided by the union of sensitive code points. A combining mark counts as one code point. Whitespace and punctuation inside annotated values count. A complete miss covers zero code points and a partial miss covers some. A wrong label or overlong span can cover an entire occurrence while failing exact scoring.
- **Substitution burden.** Track exact false positives per document, false positives with no sensitive overlap, and distinct code points substituted outside annotated spans. A boundary error can count as both a strict false positive and a strict false negative. The character metric captures the excess substitution separately.
- **Scope.** The fixed M2 model scope has 405 development and 195 holdout targets. All-sensitive scoring adds case identifiers, NIR, SIREN, SIRET and context-sensitive dates. Credit cards and generic bank accounts have zero annotated support. Their labels remain in the reference prompt and the categories are unqualified.

### Every strict error in the original M2 corpus

This analysis uses the archived Windows offline outputs. Exact typed recall was **25/33 (75.76%)**. Boundary-only recall was **27/33 (81.82%)**. Coverage was **485/485 (100%)** within the scored track. Six overlong spans and two wrong categories account for all eight strict misses. All eight were fully covered. The nine strict false positives include these eight paired errors and one unrelated span. Together they cover 58 non-sensitive characters. [Archived output](results/direct-windows-offline.json) · [Complete error records with byte offsets](m2b/m2-errors.json)

| Case | Expected | Output | Interpretation and possible action |
| --- | --- | --- | --- |
| Signature | Élise d’Aubrecourt, person | Me Élise d’Aubrecourt, person | Generic legal title. Strip only the title with a boundary-aware rule and preserve the name. |
| Address | Éclat Boréal, organization | Le siège d’Éclat Boréal, organization | Premodifier and connective. Use a validated name boundary or a second full-name occurrence before narrowing. |
| Ambiguous | Marine Chanterive, person | Marine Chanterive, organization | Exact boundary, wrong category. Roster or surrounding role evidence could resolve the plausible name reading. |
| Multiline | Monts d’Azur, organization | L’association Monts d’Azur, organization | Ambiguous inclusion of organization designators. The fixture treats « association » as descriptive. Use an explicit designator policy with exceptions for legal names. |
| Multiline | Zoé Vandel, person | Mme Zoé Vandel, person | Generic honorific. Treat it as matching context and leave it outside the name range. |
| Medium, first mention | Voûte Argentée, organization | Le cabinet Voûte Argentée, organization | Designator plus article. A confirmed canonical form elsewhere could anchor the shorter boundary. |
| Medium, second mention | Voûte Argentée, organization | cabinet Voûte Argentée, organization | Same designator ambiguity. A consistent document-level boundary decision would address both occurrences. |
| Long document | Nacre Sylvestre, organization | Nacre Sylvestre, location | Exact boundary, wrong category. Use organization cues or a declared alias with corroboration. |
| Long document | No target | parties, person | Ordinary legal noun. Suppress with evidence that the phrase denotes generic parties. |

Three M2 annotations were excluded from strict model scoring. The address already covered the nested Clairmont-des-Brumes location. The date 14 avril 2025 was policy-preserved. The SIREN 000000000 was a deterministic-only target. The original 100% figure applies to the 33 scored targets under that policy.

## Development sweep and label choice

The release-mode direct ORT adapter captured valid candidates with score strictly above 0.10 before greedy overlap resolution. Each threshold replays sorted candidates, applying the cutoff first. This lets a category-specific cutoff release an overlap for another class. The four prompts use the same pinned checkpoint, four CPU threads and M2 chunker. [Protocol](https://github.com/XavBertrand/pseudocraft/blob/04a9f180c3d0b7ffab8f77d5c833211015ca47ce/tools/m2b/protocol.json) · [Sweep and per-category results](m2b/development.json)

Development selection prioritized covered sensitive characters subject to at least 75% model-scope exact precision and at most one strict false positive per document. The one-per-document budget represents the chosen tolerance for review burden. Ties prefer more exact matches, fewer false positives, then fewer category overrides. A single ordered coordinate pass tested overrides for categories with at least ten development targets. Overrides needed at least a 0.5 percentage point gain in character coverage over the winning uniform cutoff. The budget excluded M2 at 0.55, which averaged 1.09 strict false positives per document. The frozen overrides raised coverage from 82.74% to 83.55% over the eligible uniform 0.60. Holdout inference used the M2 prompt, which was also the frozen winner's prompt. [Frozen selection](m2b/selected.json)

| Uniform M2 cutoff | Precision | Exact recall | F1 | Character coverage | Complete / partial misses | Strict FP/doc |
| ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| 0.10 | 60.12% | 74.81% | 66.67% | 93.29% | 14 / 31 | 2.36 |
| 0.20 | 65.01% | 74.32% | 69.35% | 92.60% | 17 / 31 | 1.91 |
| 0.30 | 68.66% | 73.58% | 71.04% | 90.86% | 25 / 29 | 1.60 |
| 0.40 | 70.81% | 73.09% | 71.93% | 90.21% | 30 / 28 | 1.44 |
| 0.50 | 75.13% | 72.35% | 73.71% | 87.16% | 40 / 23 | 1.14 |
| 0.55 | 75.78% | 71.85% | 73.76% | 85.88% | 43 / 23 | 1.09 |
| 0.60 | 77.96% | 71.60% | 74.65% | 82.74% | 52 / 17 | 0.96 |
| 0.70 | 80.34% | 70.62% | 75.16% | 78.47% | 65 / 12 | 0.82 |
| 0.80 | 83.04% | 68.89% | 75.30% | 75.28% | 79 / 10 | 0.67 |

![Precision–recall and character-coverage curves on the development set](m2b/precision-recall.svg)

| Prompt and rationale | Best eligible cutoff | Exact recall | Character coverage |
| --- | ---: | ---: | ---: |
| M2 short English labels | 0.60 | 71.60% | 82.74% |
| Descriptive English, including full names and full postal addresses | 0.80 | 15.56% | 19.08% |
| Descriptive French, testing similar concepts in the document language | 0.80 | 18.52% | 23.40% |
| Person, organization, location and address only, testing competition from structured labels | 0.30 | 62.96% | 68.39% |

At the same 0.30 cutoff, restricting the prompt raised location true positives from 27 to 28 and kept person, organization and address true positives at 134, 68 and 25. Most of the scope-wide drop comes from removing structured categories. Descriptive prompts change wording and span expectations together, so the experiment cannot isolate translation from prompt length or granularity. The alternatives did not meet the selection objective better than the M2 prompt and were evaluated on development data only. Across all uniform sweeps, the best exact recall was 74.81%, with 2.36 false positives per document at 0.10. Lowering the cutoff recovered character coverage faster than exact typed occurrences.

## Frozen configuration on holdout

| Split and configuration | Precision | Exact recall | F1 | Character coverage | Complete / partial misses | Strict FP/doc |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Development reference, 0.55 | 75.78% | 71.85% | 73.76% | 85.88% | 43 / 23 | 1.09 |
| Development frozen, 0.60 with overrides | 77.57% | 72.59% | 75.00% | 83.55% | 45 / 17 | 1.00 |
| Holdout reference, 0.55 | 85.06% | 75.90% | 80.22% | 85.12% | 26 / 7 | 0.74 |
| Holdout uniform, 0.60 | 85.55% | 75.90% | 80.43% | 84.43% | 27 / 6 | 0.71 |
| Holdout frozen, 0.60 with overrides | 85.06% | 75.90% | 80.22% | 84.82% | 26 / 6 | 0.74 |

The table uses model scope. On holdout the frozen configuration recovered 13 sensitive code points over uniform 0.60, while reference 0.55 covered ten more. Frozen and reference each emitted 26 strict false positives. Five had no sensitive overlap and 75 code points fell outside annotations for each configuration. Boundary-only recall was 153/195 for the frozen configuration and 152/195 for the reference. On all sensitive targets, the frozen configuration scored **62.55% exact recall / 75.01% coverage** in development and **64.35% / 75.41%** on holdout. [Development](m2b/development.json) · [Holdout](m2b/holdout.json)

### Per-category errors and remaining misses

| Model category | Development exact / support | Development coverage | Holdout exact / support | Holdout coverage |
| --- | ---: | ---: | ---: | ---: |
| Person | 134 / 160 | 98.39% | 51 / 70 | 90.88% |
| Organization | 67 / 85 | 93.66% | 34 / 40 | 99.36% |
| Location | 29 / 35 | 100% | 15 / 15 | 100% |
| Address | 25 / 30 | 81.14% | 13 / 15 | 87.79% |
| Email | 4 / 30 | 44.00% | 0 / 10 | 30.67% |
| Phone | 15 / 25 | 86.11% | 15 / 20 | 77.42% |
| IBAN | 10 / 20 | 68.00% | 5 / 5 | 100% |
| License plate | 0 / 5 | 20.00% | 5 / 5 | 100% |
| Passport | 5 / 5 | 100% | 5 / 5 | 100% |
| Username | 0 / 5 | 0% | 0 / 5 | 0% |
| URL | 5 / 5 | 100% | 5 / 5 | 100% |

The frozen model had 111 development strict misses within scope, comprising 45 complete misses, 17 partial misses, 43 fully covered boundary errors and six exact-boundary category errors. The 47 holdout strict misses comprise 26 complete misses, six partial misses with category errors, ten fully covered boundary errors and five exact-boundary category errors. All 65 development and 35 holdout rule-only targets were fully missed by the selected model.

- **Structured values.** All five holdout HR-register emails, five dotted phone numbers and five transcript usernames were completely missed. The model classified email fragments such as `+1900@bureau-19.invalid` as phones. Compact phones, spaced IBANs and license plates were recurring misses in development tables. The held-out plate column had five exact hits, showing sensitivity to context and formatting.
- **Names and aliases.** After augmentation the holdout still had eight completely missed person mentions and ten boundary errors that fully covered the name. Surname-only cartouche entries accounted for five complete misses. Some short organization aliases landed in the wrong class. Exact spelling alone cannot establish identity for a generic word such as « fenêtre ».
- **Address boundaries.** Multiline addresses lost the building or street prefix and sometimes appeared as narrower place spans. Address cueing and contiguous field parsing could recover missing content. Separately mentioned locations need their own policy.
- **Fixture limitations.** Five variants within a family share one writing pattern. Email domains use `.invalid` and identifier fixtures use simple synthetic formats. The splits exercise format and context changes, with limited evidence for rare categories or messy natural inputs. [Occurrence-level false negatives and overlaps](m2b/holdout.json) · [Development error records](m2b/development.json)

## Structured and propagation probes

The isolated Python probes extend the frozen model output with validated structured matches, canonical full-name matching, or contextual aliases. A validated structured span can supersede contained model candidates. An intersection that extends outside the rule span remains unresolved. The propagation modes allow a superset to take over a contained match in the same category. All probes operate on original offsets after detection. [Probe implementation](https://github.com/XavBertrand/pseudocraft/blob/04a9f180c3d0b7ffab8f77d5c833211015ca47ce/tools/m2b/probes.py)

| Addition to frozen model | Development exact recall / coverage | Holdout exact recall / coverage | Holdout precision |
| --- | ---: | ---: | ---: |
| None | 62.55% / 75.01% | 64.35% / 75.41% | 85.06% |
| Structured rules | 85.11% / 94.66% | 86.09% / 93.93% | 90.00% |
| Canonically equivalent full names | 62.55% / 75.01% | 64.78% / 75.79% | 85.14% |
| Full names with declared or titled aliases | 63.83% / 75.56% | 65.22% / 75.87% | 85.23% |
| Structured rules and propagation | 86.38% / 95.21% | 86.96% / 94.39% | 90.09% |

This table uses all sensitive targets. The combined holdout probe reached **200/230 exact** and **3,532/3,742 covered code points**, with 13 complete and two partial misses. The rules recovered all annotated held-out emails, phones, IBANs, NIRs, SIRENs, SIRETs, birth dates and case IDs. Compact phone matching also substituted five non-phone stock references in development. Compared with rules alone, propagation added six development exact hits and two holdout exact hits. The experiment gives priority to structured rules over automatic short-alias expansion.

## Broader tensor, cutoff and chunk checks

An isolated GLiNER 0.2.25 and ORT 1.24.3 run with the same graph compared 11 chunks from five development documents and four stress inputs. All range offsets matched. Five of six tensors matched by SHA-256. `span_idx` also matched after zeroing masked Python slots, which retain out-of-range indices while Rust uses zero placeholders. Across 95 threshold-and-chunk comparisons, no decoded offset or category changed and the maximum shared score delta was approximately **3 × 10⁻⁸**. Nine chunks exercised a decision change around an emitted score. [Parity evidence](m2b/parity.json)

The expanded corpora reached at most 344 prompted subtokens in development and 257 on holdout. The stress graph executed with 501 and 625 subtokens. The 384-word stress input ran, and a single unbroken 385-word input failed the entire Rust capture before a report was written. The Python collator truncated it to 384. Another stress address crossed a disjoint M2 chunk cut despite fitting within the model's span width. M3 needs a token-aware fallback and overlaps, plus correctness tests around seams, long spans and extreme encoder input. The configured 512 position count is a conservative starting cap to validate. Execution at 625 leaves positional quality and a safe product limit open.

## M3 implementation priorities

1. Keep the existing joint prompt in this order. `person`, `organization`, `location`, `email`, `phone_number`, `iban`, `credit_card`, `bank_account`, `address`, `license_plate`, `passport`, `username`, `url`. Retain uniform 0.55 as the comparison and initial integration setting. Leave category overrides experimental. The frozen alternative reduced development substitution burden under the chosen budget, with no holdout privacy improvement over the incumbent. Reassess thresholds jointly with rules on new development families and use a fresh holdout for final qualification.
2. Add deterministic Rust matchers for email, French phone formats, IBAN, NIR, SIREN/SIRET, cue-qualified case or dossier references and explicitly sensitive dates. The read-only Python code has email, broad phone, compact IBAN, digit-count registration and date patterns. Its transformer structured pass uses the first four and preserves dates by default. Preserve good email boundaries and expand format coverage with separator-aware parsing, checksums where applicable and contextual validation. Qualify real format edge cases and registration exceptions. Require phone cues for ambiguous compact strings, reject trailing digit fragments, and distinguish dates and stocks from phone numbers. Validate calendar dates and establish the privacy policy for dates and business IDs before substitution. [Python regexes](../../../../PycharmProjects/AnonymApp/tmp/anonymizer.py) · [Transformer reconciliation](../../../../PycharmProjects/AnonymApp/tmp/transformer_anonymizer.py)
3. Add cue-based address and username proposals with bounded line and field parsing. Parse address components such as number, street, building, postal code and locality. Require supporting cues and measure multiline recovery and overcapture. Use field labels for logins and license plates before proposing a substitution. These additions remain to be measured. Keep confidence and provenance on candidates so validated structured spans can supersede fragments without dropping uncovered tails or masking public boilerplate.
4. Run propagation document-wide after mandatory inference and structure validation. Start with high-confidence, multiword, full-surface matches using Unicode case folding and canonical equivalence with original offset mapping. Require lexical boundaries including hyphens and apostrophes. Strip an honorific only when evidence supports the shorter entity. Keep separate links for person initials, titled surnames and declared organization aliases. Proceed with automatic aliases only when ownership is uniquely corroborated and context agrees. A single seed cannot rule out homonyms. Route conflicts, unqualified surnames, initial-only matches and overloaded acronyms to review. Avoid fuzzy, accent-stripped and substring replacement. Assign stable session pseudonyms after overlap resolution and verify reversal against the emitted substitutions.
5. Validate integration on distinct text families with lookalike identifiers, short or coincident aliases, encoder and chunk seams, sensitive headings and mixed scripts. Report exact recall, character coverage and substitution burden independently. Preserve failure gates when inference or integrity checks fail. The experiments fell short of the suggested 90% GLiNER recall, 98% hybrid recall and 99% coverage. Structured rules produced the largest measured gain. Address field coverage and context-aware names and logins remain the next candidates.

## Reproduction and verification

Run from the repository root with the permanently provisioned graph and the same local ORT 1.24.3 CPU library used in M2. Use Python 3.10 or later to score results and the isolated M2 Python environment with copied reference modules for the separate parity probe.

```bash
export PYTHONDONTWRITEBYTECODE=1
out=$(mktemp -d)
fixtures=tests/fixtures/gliner/m2b
graph="$HOME/.local/share/pseudocraft/models/gliner_multi_pii-v1/1fcf13e85f4eef5394e1fcd406cf2ca9ea82351d"
runtime=/tmp/pseudocraft-m2/python-env/lib/python3.11/site-packages/onnxruntime/capi/libonnxruntime.so.1.24.3
runtime_sha=12e097b0705253189cd2cde73a091febefb7348edcfe606cd54aec010a4bab2b
manifest="$PWD/tools/m2/local-model.sha256"
(cd "$graph" && sha256sum -c "$manifest")
sha256sum -c tools/m2b/frozen.sha256
python3 tools/m2b/corpus.py --check
cargo build --offline --locked --release -p gliner-bench --features native
bench=target/release/gliner-bench

python3 tools/m2b/evaluate.py m2 "$out/m2-errors.json"
python3 tools/m2b/evaluate.py prompts-dev "$out/dev-prompts.json"
"$bench" quality "$graph" "$runtime" "$runtime_sha" "$fixtures/dev.json" "$out/dev-prompts.json" "$out/dev-scores.json"
python3 tools/m2b/evaluate.py dev "$out" --cache "$out/dev-scores.json"
python3 tools/m2b/evaluate.py prompts-holdout "$out" > "$out/holdout-prompts.json"
"$bench" quality "$graph" "$runtime" "$runtime_sha" "$fixtures/holdout.json" "$out/holdout-prompts.json" "$out/holdout-scores.json"
python3 tools/m2b/evaluate.py holdout "$out" --cache "$out/holdout-scores.json"
python3 tools/m2b/plot.py "$out/development.json" "$out/precision-recall.svg"

/tmp/pseudocraft-m2/python-env/bin/python tools/m2b/parity.py \
  --executable "$bench" --assets "$graph" --runtime "$runtime" \
  --runtime-sha256 "$runtime_sha" --reference-copy /tmp/pseudocraft-m2/reference-copy \
  --output "$out/parity.json"
```

Verification passed for formatting, headless Clippy, eight Rust tests in the regular headless suite, the separate real-graph Unicode test and six evaluation unit tests. The development and holdout results, selected configuration and SVG reproduced byte-for-byte from a separate score capture. This milestone reused archived M2 Windows evidence for the original error analysis. New evaluation and parity runs were headless on the development machine.
