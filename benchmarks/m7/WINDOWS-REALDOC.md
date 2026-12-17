# Qualification automatique Windows locale depuis WSL

La qualification indépendante garde les documents, les annotations et les décisions de revue
hors du dépôt et hors CI. Ne pas modifier le corpus gelé à partir des sorties de la PR. Le test
automatique ne valide ni une omission ni une décision ambiguë à la place du relecteur.

## Rejeu à l'identique

Depuis le checkout **au SHA commité du banc commun**, dans WSL sur Windows 11 x64 (PowerShell 7.4+,
interopérabilité, Python Windows 3.11+, Rust et outils MSVC comme pour le diagnostic géométrique) :

```bash
./scripts/build-geometry-diagnostic-windows-from-wsl.sh --m7-pdf-e2e --revision 28e0d09f5611104b5783a67bf12701eefac2dcb9
./scripts/build-geometry-diagnostic-windows-from-wsl.sh --m7-pdf-e2e --revision 0cab16cfbcd3b96280a62de74658efaf439ac521
```

Noter les deux dossiers Windows privés affichés. Ces builds utilisent les sources commitées
uniquement, avec le même programme de mesure compilé sur chacune des deux révisions. Le build
conserve les contrôles d'empreintes et le worker PDFium confiné ; l'exemple ne remplace aucun
composant de production. Les modèles GLiNER, OCR et orientation, et l'ORT déjà vérifiés doivent
être accessibles localement à Windows. On peut fournir le wheel pré-téléchargé du PDFium à
l'étape de build via `--wheel`. Le rejeu ne télécharge rien.

Lancer pour chaque build (tous les chemins sont sur un lecteur Windows local monté par WSL) :

```bash
./scripts/run-m7-pdf-local-from-wsl.sh \
  --build-dir "$BUILD" --manifest "$MANIFEST" \
  --ocr-assets "$OCR_ASSETS" --gliner-dir "$GLINER_DIR" --ort-dll "$ORT_DLL" \
  --report "$REPORT" --profile nominal
```

Garder exactement les mêmes entrées, actifs, poste Windows et profil pour les deux lancements,
avec deux chemins de rapport neufs et en dehors du dépôt. Pour une campagne sous charge,
définir un profil distinct et l'utiliser pour les deux révisions. Le libellé est une déclaration
de l'auditeur, pas une mesure de la charge injectée.
Le rapport privé enregistre les SHA de la source et de son arbre, du banc et de ses octets,
des exécutables, de PDFium, d'ORT et des modèles, ainsi que l'empreinte du manifeste et du poste.
Les empreintes privées restent locales. La CI séparée teste le banc sur les deux archives Windows,
sans ouvrir le corpus privé. Comparer les
deux rapports locaux et produire un résumé neuf hors du dépôt :

```bash
python3 benchmarks/m7/compare_pdf_local.py "$REPORT_M72" "$REPORT_M721" "$COMPARISON"
```

Le comparateur refuse les rapports incomplets, les révisions inattendues et les provenances
incompatibles. Le delta de résidus exacts ne porte que sur les exports communs dont le périmètre,
la couverture et la projection effectivement utilisée peuvent être établis comme équivalents.
Les exports du seul candidat et les projections différentes sont des résultats séparés,
non des deltas de fuite. Un code non nul peut accompagner un rapport partiel ou zéro export ;
ne jamais interpréter ce dernier comme une absence de fuite.

Le manifeste de transport reprend le schéma versionné de `prepare_pdf_e2e.py` :
`version: 1`, `synthetic_only: false`, `cases` avec `id`, `file`, `sha256`,
`reference_text`, `sensitive_mentions`. Le banc accepte de 1 à 128 PDF non vides
(16 Mo maximum chacun), aux noms relatifs simples dans le même dossier que le manifeste ;
le manifeste peut référencer des **copies aux octets identiques** nommées selon ce profil.
Ne pas modifier les documents, les transcriptions ni les annotations gelés : si le
format de référence local diffère, préparer un manifeste de transport distinct et
vérifier que la conversion ne change ni les valeurs attendues ni leurs occurrences.
Les occurrences doivent être présentes dans la transcription de référence, après
normalisation des espaces et NFC ; ne pas inventer d'annotation pour faire passer un cas.

## Interprétation et revue indépendante

Le banc appelle le service Windows, les modèles locaux, le worker LPAC, le stockage SQLite
protégé via DPAPI et le chemin normal de publication TXT et de restauration. Il mesure
les pages rendues, les lignes reconnues observables, CER/WER lorsqu'ils sont calculables,
le statut de blocage ou d'export, les occurrences résiduelles exactes et la restauration.
Les mesures de résidus par correspondance exacte ne démontrent ni l'absence de fuites
partielles ni la justesse des associations tabulaires.

Aucune décision de revue n'est simulée et les exports automatiques temporaires ne sont
pas conservés. Dans l'application native, rejouer **séparément** les cas à arbitrer
avec les décisions indépendantes déjà fixées, puis exporter dans un nouveau dossier
local hors dépôt. Pour ces exports, auditer les associations numériques par cellule,
les résidus partiels, la cohérence des alias et les écarts OCR en partant de la vérité
terrain. Ne pas fusionner ce bilan humain et le rapport sans décisions. Ne publier
ni détail privé ni empreinte du manifeste privé sur GitHub ; ne partager que les agrégats
autorisés. Le rapport local ne prétend pas mesurer CPU ou mémoire à lui seul.

Voir le [protocole de clôture](WINDOWS-REALDOC-FINAL-AUDIT.md) pour le nouveau gel indépendant,
la vérification dans l'application réelle sur R10/R19 et le verdict à remettre à l'auditeur.
