# M3A — Headless Rust TXT engine

## Implementation

- [x] Keep the TXT engine in `anonym-core` and the native backend behind the `native` feature. Use the pinned M2 graph, tokenizer and ORT runtime, the 13 M2 labels, a strict 0.55 score cutoff and four CPU threads. Verify assets against embedded hashes before loading and disable ORT telemetry.
- [x] Separate `detect` from `TxtSession::rewrite` so the caller can remove a detection or replace it with `Detection::manual`. Reports carry typed categories, confidence, provenance and half-open UTF-8 byte offsets into the decoded body. An internal digest binds each report to its original bytes.
- [x] Combine model inference, validated structured rules and one document-wide propagation pass. On a model, asset, encoding, range, allocation or inverse-verification error, return a typed error before committing a result.
- [x] Assign French-style pseudonyms and an exact inverse in memory. Preserve source bytes outside replacements, including accents, line endings, whitespace and an optional UTF-8 BOM. The byte-in/byte-out API leaves control of file I/O with its caller.
- [x] Provide session and artifact-revision restoration, the existing rich segment shape, occurrence counts and synthetic manual testing. Verify every emitted pseudonym in order and compare the restored body byte-for-byte against the input before updating the session.
- [x] Measure the integrated engine with frozen synthetic data and archive [the benchmark](../benchmarks/M3A-hybrid-evaluation.md) and [machine-readable results](../benchmarks/m3a/results.json).

## Detection and propagation

The M2 speaker and sentence boundaries provide an 800-code-point soft cut. Each window adds up to 11 model words on each side. If the prompted tokenization exceeds 512 subtokens or 384 words, inference retries smaller word windows with overlap. A single word that exceeds the encoder budget fails processing. Accepted model outputs carry original byte offsets across all windows. Score, then span length and position, resolve ties after typed source priority. Structured rules take precedence over intersecting model candidates. A crossing overlap can lose the part outside the winning range.

Structured rules cover email, French phone numbers, French IBAN, SIREN/SIRET, NIR, case IDs, explicitly cued birth dates, logins, French-format plates/passports and postcode-backed addresses. Compact domestic phones and plates require a nearby cue or a recognized table column. Checksums constrain deterministic detection of IBAN, NIR and business identifiers. Building lines and comma or newline separators can precede the street/postcode/locality fields. Generic dates and unknown layouts may pass through. Basic shape checks suppress model guesses such as bare telephone labels. Credit-card and generic bank-account support is model-only and has zero holdout annotations.

The propagation pass uses the accepted original detections as seeds. High-confidence multiword names and other eligible seed surfaces can repeat at compound-aware boundaries with NFC, lowercase and straight/curly apostrophe equivalence. Titles and labeled recipient fields support a capitalized surname when its owner is unique. A capitalized initial plus surname requires a matching full-name seed. Uppercase organization acronyms require an explicit declaration and one owner. Weaker plausible full person detections can block ambiguous aliases. An alias cannot seed another match. Distinct people with identical recorded names and unseen homonyms remain ambiguous. Case folding covers canonical French variants without transliteration, fuzzy match, or accent stripping.

## Assignment and restoration

Session creation obtains randomness from the OS. Synthetic tests supply a fixed seed. Full name variants and attributable initials, surnames and organization abbreviations use an allocated base. A distinct exact spelling can require its own emitted value to preserve exact reversal. Person bases reserve unique generated surnames within the session. Extensions or alternate spellings can disambiguate a short or cased pseudonym. An existing session pseudonym that occurs in newly supplied source content blocks that processing attempt. A bounded allocation failure preserves the preceding revision. A returned artifact carries the revision that created it, so a later session update cannot change its restoration.

Emails and URLs use `.invalid`. Phone, IBAN, NIR, SIREN/SIRET, credit-card and other structured substitutes retain applicable grouping or separators and use deliberately unusable prefixes, check digits or positions. An address uses postcode `00000` where a postcode exists and a fictitious marker otherwise. Some model-only shapes receive a visibly synthetic substitute. The engine does not infer legal sex or link login, contact, location and corporate identifiers across categories. French-style name pools may coincide with actual people or entities.

One nonzero, signed day shift per session preserves ordering and exact intervals **among transformed dates**. French month names, numeric dates, separators and whitespace retain their respective shapes where possible. Unchanged dates can alter apparent intervals with shifted dates. A date that cannot use the established shift or cannot receive a unique rendered pseudonym fails allocation.

Restoration is case-sensitive and exact, with Unicode word and hyphenated compound boundaries, longest matching text at a given position and a single pass over the response. It preserves literal whitespace and punctuation, with one rich segment for each restored occurrence. An emitted acronym, spelling or capitalization variant can be restored as its own exact key. New case changes, Unicode normalization, rearranged punctuation or spacing, omitted accents and unrecorded abbreviations remain literal unless they contain another complete emitted key. Grammar and plausible identity of an altered mention are outside exact restoration.

## Reproduce

Use the local pinned M2 assets with no downloads. Choose `smoke`, `dev` or `holdout` for the example. The example uses bundled synthetic fixtures and emits JSON counts, spans and timings.

```bash
cargo fmt --all --check
cargo clippy --locked -p anonym-core -p gliner-bench --features gliner-bench/native --all-targets -- -D warnings
cargo test --locked -p anonym-core
cargo test --locked -p anonym-core -p gliner-bench --features gliner-bench/native
cargo build --locked --release -p anonym-core -p gliner-bench --features gliner-bench/native --examples --bins
cargo test --locked --release -p anonym-core --features native --test txt_native -- --include-ignored --test-threads=1
target/release/examples/m3a_synthetic "$PSEUDOCRAFT_MODEL_DIR" "$PSEUDOCRAFT_RUNTIME" smoke
```

The two environment variables identify the M2 model directory and local ORT library. Automated coverage includes every category, real inference, malformed model output, missing and corrupt assets, fail-closed processing, overlapping ranges, Unicode, multiline detection, deliberate collision cases, round trips, input file preservation and session isolation.

WSL2 verification passed Rust formatting, Clippy with warnings denied, the default and native test suites, pinned-asset integration tests and release builds. The historical direct-adapter NFD regression also passed. The desktop Tauri version check, 18 frontend tests, frontend production build and Windows MSVC release-profile compile check with embedded frontend assets passed. The compile check ended before native Windows linking or launch.

## Remaining gates

M3B can integrate the headless engine into the existing Tauri workspace. It still needs native Windows execution, explicit export safeguards, review and output status, WebView2 memory measurement, and end-to-end Windows acceptance. The holdout establishes synthetic performance and identifies gaps. Confidentiality qualification still requires new independently annotated data and review of remaining misses. Persistent mappings and recovery belong to M5.
