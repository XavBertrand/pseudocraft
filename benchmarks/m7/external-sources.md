# External qualification sources

**Vendor scores are not PseudoCraft scores.** Reuse a published number as a
head-to-head comparison only if the release and partition, input/output format,
coverage policy, labels, unit of matching, scoring code, and review policy agree.
For every run publish those choices, document/span counts, excluded labels and
unavailable cases. Keep public external results separate from the independent
PseudoCraft qualification suite, and never infer real-world residual risk from
the results of a corpus of generated text.

| Source | Availability, rights and evidence | Use in M7 |
|---|---|---|
| [PII-INDEXBENCH authors](https://pii-index.vercel.app/): [paper](https://openreview.net/forum?id=1QDNsQ3BVD), [code](https://anonymous.4open.science/r/PII_index-07E3/) | The authors publish links to a frozen CSV and scorer: 12,079 synthetic English documents (9,059 train, 1,207 validation, 1,813 test), indexed targets and protected-value maps. The cited vendor reports v1.2 as CC BY 4.0; the advertised [CSV endpoint](https://pii-index.vercel.app/downloads/pii-indexbench-final-dataset.csv) returned HTTP 404 in our independent check, so the exact bytes and accompanying license are not yet attested. | Candidate for full evaluation after verifying download, license and SHA-256. Use untouched test records first and preserve author partition. Author Type-F1, Index-F1, token accuracy, and surface leakage are distinct from entity overlap F1. Do not compare the held-out test-only result with a vendor score on the entire release. |
| [AI4Privacy PII-Masking-300k](https://huggingface.co/datasets/ai4privacy/pii-masking-300k) and [actual LICENSE](https://huggingface.co/datasets/ai4privacy/pii-masking-300k/blob/main/LICENSE.md) | Synthetic, including French. The actual license restricts access to academic/non-commercial purposes, requires acknowledgment for academic use and says companies must discuss commercial licensing. The vendor evaluation used the full 47,566-document validation split, not every record implied by the product name. Incomplete/selective annotation is documented by the vendor, including unlabelled organizations. | Do not download, cache or redistribute from public/commercial CI without clearance. Do not override legal terms based on public availability or a metadata tag. |
| [AI4Privacy OpenPII 1.5M](https://huggingface.co/datasets/ai4privacy/pii-masking-openpii-1.5m) | Distinct flagship corpus, card states CC BY 4.0; synthetic, including French. Pin a revision, locale, and untouched test split before using it. | Candidate for separate opt-in CI after testing the offset/protocol mapping and sampling annotation quality. Not an equivalent replacement for the vendor's 300k validation split. |
| [Gretel multilingual synthetic finance](https://huggingface.co/datasets/gretelai/synthetic_pii_finance_multilingual) | Apache-2.0, includes official train/test splits and finance documents with generated text and annotated intervals. The pinned France test shard contains 443 documents. The creator describes generated labels and automated quality checks, not exhaustive human adjudication. | Optional local full-profile adapter below. This gives external FR evidence and financial document variety; it does not measure OCR, re-identification, identity grouping, or actual legal-practice confidentiality. |
| [Jožef Stefan Institute synthetic multilingual PII](https://huggingface.co/datasets/E3-JSI/synthetic-multi-pii-ner-v1) | Card marks MIT, 2.97k train-only examples in seven languages including French, with legal/financial/banking/medical/general domains. | Candidate for external diagnostics, not an independently published holdout. Check labels, repeated occurrences and token/byte conversion. Do not combine with Gretel or PseudoCraft results into one opaque score. |
| [MultiCoNER II](https://multiconer.github.io/dataset) and [dataset card](https://huggingface.co/datasets/MultiCoNER/multiconer_v2) | CC BY 4.0 per card. Published French train/dev/test: 16,548/857/249,786 token-labelled samples. The Hub viewer cannot execute its legacy loader script; use official files. Its taxonomy covers fine-grained named entities, not financial or administrative identifiers. | Auxiliary test using an explicit PER/ORG/LOC mapping. Do not reproduce real names in CI reports. A complementary [curated six-genre French NER gold study](https://aclanthology.org/2024.lrec-main.1495/) is useful for annotation protocol and type mapping, not a basis for a PII gate; verify per-source rights before reuse. |
| [RAT-Bench paper](https://arxiv.org/abs/2602.12806), [data](https://huggingface.co/datasets/imperial-cpg/rat-bench), [scorer](https://github.com/imperial-aisp/rat-bench) | Re-identification risk and utility rather than individual span accuracy. The dataset card lists MIT metadata; the scorer's repository does not show a license file. The paper's pipeline uses CorrectMatch and separately obtained weighted US census microdata (the checked-in population sample is illustrative), and no French split is documented in the dataset card. | Defer default CI integration. If reproducible, run a separate controlled study using pinned scorer, attacker, population and inputs, on published benchmark records only. Do not transfer private text or mapping tables. Do not claim that a low risk score makes reversible PseudoCraft output anonymous. |

## Commercial comparators

- [Hexagone AI on PII-INDEXBENCH](https://www.hexagone.ai/en/research/indexbench)
  self-reports 93.5% precision, 97.9% recall, 95.7% overlap F1 and 74.1%
  exact-bound F1 on all 12,079 documents / 226,428 annotated values, using its
  production API in masking mode. The report notes uneven annotation of repeated
  mentions, missing-label handling and a different precision rule for one row.
  Its output-level scorer and matching/ignored-region rules are not assumed
  equivalent to M7's strict, typed, one-to-one spans.
- [Hexagone AI on AI4Privacy 300k](https://www.hexagone.ai/en/research/ai4privacy)
  self-reports 80.2% precision, 95.3% recall, 87.1% overlap F1 and 67.7%
  exact-bound F1 on 47,566 documents / 293,712 spans. For 8,390 French
  documents the published precision/recall is 81.9%/95.9%. No direct comparison
  with the Gretel FR or synthetic PseudoCraft run is valid.
- [Hexagone's French medical study](https://www.hexagone.ai/fr/research/medical-dataset)
  offers a downloadable pack: 200 documents / 246 pages / 6,718 labels (67
  native, 86 scans, 47 more degraded), derived from fictitious PARHAF clinical
  text and invented identifiers. Its reported direct-identifier recall is 98.6%,
  with two of 5,678 still readable in delivered PDFs. It allows fuzzy OCR
  matches and one detected entity covering multiple annotated labels, and its
  leakage outcome checks PDF pixels. M7's Markdown checks and those scores are
  not interchangeable. Pin and verify the whole pack's rights and contents
  before any adoption, not just the PARHAF source license.
- [Tonic PrivacyBench](https://huggingface.co/datasets/TonicAI/Privacy-Bench) and
  [Hexagone's v2 results](https://www.hexagone.ai/en/research/privacy-bench) use
  21 synthetic workspaces and an external LLM judge. Hexagone's reported
  macro recall/coherence/combined scores are 93.7%/94.0%/88.1%. The workflow
  includes file families PseudoCraft does not currently handle; the report
  also describes applying one replacement to shared first names of distinct
  people, which conflicts with the M7 critical identity gate. Tonic's newer
  [v2.5 release](https://www.tonic.ai/ai-model-benchmarks/privacy-bench)
  updates the annotations and combined metric.
- [Lexanon Banco measures](https://lexanon.fr/banco/) give 95.6% recall /
  93.6% precision (Banco 1.5) and 99.0% / 98.9% (Pro). They describe an
  internal corpus and review-time estimate, without a reproducible corpus,
  partition and matching spec on that page. Treat them as vendor claims, not
  independent or comparable scores.

## Proposed local control comparator

Presidio, [originally Microsoft, now Data Privacy Stack](https://github.com/data-privacy-stack/presidio/blob/main/docs/project_transition.md),
is a practical first comparator for text spans: pin an analyzer release, exact
French spaCy model, supported languages/countries, confidence thresholds and
recognizer YAML; produce the M7 offsets on identical inputs without modification.
Run a stock FR configuration and a separately named FR rules configuration if
needed, with rules decided from the development partition only. Do not treat
Hexagone's published English `en_core_web_lg` Presidio configuration as this
French comparator, and report only what each pipeline supports. Test local
anonymization/reversibility separately; equivalent span extraction alone does
not imply equivalent output.

## Optional Gretel FR adapter (development only)

Install PyArrow separately in a development environment (tested with 26.0.1). The adapter does not
fetch any data, accepts only the pinned public test shard, and creates a new file.
Keep the downloaded Parquet and converted JSON outside the checkout:

```sh
curl -fL 'https://huggingface.co/datasets/gretelai/synthetic_pii_finance_multilingual/resolve/3a44850c478f01b157b0ba0f02013a55920007de/data/France_test-00000-of-00001.parquet' -o /tmp/gretel-fr-test.parquet
python benchmarks/m7/import_gretel_fr.py /tmp/gretel-fr-test.parquet /tmp/gretel-fr-test.m7.json
```

[Published pointer](https://huggingface.co/datasets/gretelai/synthetic_pii_finance_multilingual/raw/main/data/France_test-00000-of-00001.parquet):
397,822 bytes, SHA-256
`39fc2777822bbecab2d89bb23cbed40d9825ff4117897b8b025c02287f4ba845`.
The importer converts half-open Unicode character intervals to UTF-8 bytes
without normalizing the source. It checks bounds and verifies surface forms
where supplied. Compatible labels are explicitly projected; unknown and
ambiguous labels are counted and omitted. **A prediction on unprojected gold
may be counted as an apparent false positive.** Keep that limitation alongside
any reported score; the result is not the benchmark owner's scorer. These
development dependencies are not shipped with PseudoCraft.

## État des sources demandées et portes d’entrée

- **[FR-PII-Bench v0](https://huggingface.co/datasets/JaqueBill/fr-pii-bench)** :
  licence CC BY 4.0, 300 documents juridiques/administratifs synthétiques dans
  l’unique partition publiée, étiquetée `train`. Intégré comme test externe
  descriptif, pas comme holdout officiel. Les 55 mentions `FISCAL` ne sont pas
  assimilées au NIR, ni à un autre identifiant français.
- **[OpenPII 1.5M](https://huggingface.co/datasets/ai4privacy/pii-masking-openpii-1.5m)** :
  CC BY 4.0, distinct de 300k. Validation officielle : 326 463 lignes ; 25 946
  francophones dont 8 639 étiquetées `fr` et région `FR`. Adaptateur validé
  sur le fichier natif épinglé, y compris les surfaces et les offsets. La
  campagne initiale retient 2 400 cas FR ; le profil complet couvre la
  partition FR admissible. Les prénoms/noms séparés ne sont pas fusionnés dans
  le gold, et les éléments isolés d’adresse ou `SOCIALNUM` non typés ne
  deviennent pas automatiquement des adresses/NIR français.
- **[French-PII-Eval](https://huggingface.co/datasets/TheoDB/french-pii-eval)** :
  2 500 cas de test sur la révision `22bbc3ed23f2df8e661fcd2fde637661bbb553a3`.
  Pas de licence déclarée ni de fichier de licence trouvé. La lignée inclut
  TypicaAI, Isotonic (dérivé d’AI4Privacy) et Dataiku. Pas de cache ni de score
  avant clarification des droits ; ne pas l’additionner comme preuve
  indépendante de la famille AI4Privacy.
- **AI4Privacy 300k** : manifeste accessible, fichiers de validation français
  repérés mais non téléchargés dans M7, droit d’usage adapté non établi.
- **PII-INDEXBENCH** : l’[alternative des auteurs](https://anonymous.4open.science/api/repo/PII_index-07E3/file/ARTIFACT_MANIFEST.json)
  contient effectivement le code, mais ni corpus ni tables de correspondance.
  Le CSV officiel retourne 404 ; impossible de vérifier la version 1.2 et
  reproduire honnêtement le score Hexagone. Ne pas prendre la publication
  du vendeur pour une autorisation de réutiliser un autre artefact.
- **[PII-Bench](https://github.com/shenhao-stu/PII-Bench)** : source épinglée à
  `b28c1345d8264b08510d8fba4528cbd70a4bbe24`, données CC BY 4.0 et
  scoreur Apache-2.0. Les quatre fichiers nettoyés publics ont été lus et
  vérifiés (2 842 lignes mais 1 421 descriptions distinctes ; `hard` reprend
  des descriptions des autres partitions). La tâche officielle 1 score des
  ensembles de valeurs par rôle/sujet ; les tâches 2/3 sont guidées par une
  requête. À exécuter dans une piste séparée, pas dans le micro-F1 des offsets
  français. Ne pas former un holdout en mélangeant les lignes.
- **[TAB](https://github.com/NorskRegnesentral/text-anonymization-benchmark)** :
  MIT, cas réels de la CEDH en anglais, train/dev/test officiels ; le fichier
  test auteur vérifié contient 127 cas (révision
  `558e09e26d6b36f5f78440074e6a233946d98bd9`,
  SHA-256 `cd0f0f15f84a8739654c7cf30c6be8ce27b051ef73974d39d792a0cb8c846379`).
  Plusieurs annotations par document, distinction direct/quasi-identifiant et
  coréférence ; scorer séparément selon le protocole officiel, sans fusionner
  les annotateurs. Données réelles hors CI et hors dépôt.
- **RAT-Bench** : artefacts anglais des auteurs effectivement récupérés,
  100 cas par niveau (révision données
  `e439e9171dd43c5e26d91b678e3df6264fea5239`). Pas d’annotation exhaustive
  de chaque intervalle, pas de population FR. Le test doit rester une
  étude distincte de réidentification, avec population PUMS pondérée et
  adversaire explicitement définis. Le fichier d’exemple n’est pas le corpus
  de population complet et ne suffit pas pour reproduire les résultats.

Le [manifeste d’ingestion](external-corpora.json) fixe les versions, tailles,
empreintes, partitions et attributions exploitables. Aucun doublon exact
après NFKC, casefold et normalisation des espaces n’a été trouvé entre Gretel,
FR-PII-Bench et la partition FR entière d’OpenPII. Cela n’exclut pas les
générateurs de gabarits ressemblants ou les doublons approximatifs.
