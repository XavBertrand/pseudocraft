# M7 : qualification permanente de PseudoCraft

Le score doit changer quand le moteur change, pas quand une règle ou une
annotation est ajustée pour le faire monter. Aucun changement du moteur de
production, de l’interface, du confinement LPAC ou du packaging.

[Clôture M7.0 et preuves](m7.0-closeout.md) · [Reproduction WSL et Windows](reproduce.md)

## Exécuter depuis le dépôt

Rust 1.95, fichiers GLiNER de la [release épinglée](../../tools/m3b/model-release.json),
bibliothèque dynamique ORT [épinglée par plateforme](../../tools/m2/runtime-assets.json).
Le chemin du modèle doit viser le répertoire contenant `model.onnx`,
`tokenizer.json` et leurs métadonnées. Préparer les actifs sur un poste autorisé ;
les passes locales suivantes sont hors ligne. Une erreur de modèle empêche la
mesure : il n’y a jamais de repli sur des scores simulés.

```text
cargo run --release --locked -p anonym-core --features native --example m7_qualification -- run regression benchmarks/m7/corpus.json MODEL_DIR ORT_FILE /tmp/baseline.json /tmp/baseline.md
cargo run --release --locked -p anonym-core --features native --example m7_qualification -- compare baseline.json candidate.json comparison.json comparison.md
```

Sous Windows, remplacer les chemins Unix par des chemins Windows hors du dépôt
et `ORT_FILE` par le chemin de `onnxruntime.dll`. Tester le calcul lui-même avec
`cargo test --locked -p anonym-core --features native --example m7_qualification`.
Le corpus public est épinglé par `corpus.sha256`. Sa régénération, réservée à
l’édition concertée des annotations, ne consulte aucune prédiction.

- `smoke` : cas critiques publics rapides.
- `regression` : corpus public figé. La partie M2B historique est déjà exposée ;
  elle contrôle les régressions, mais ne sert pas de preuve de généralisation.
- `full` : lit toutes les partitions du corpus fourni. Un corpus public
  externe compatible peut être passé explicitement. Les campagnes publiques
  restent limitées aux sources épinglées autorisées ; aucun corpus sous
  licence incertaine ne fait partie de la CI.
- `local-private` : corpus annoté préparé localement, jamais sur Actions.
  Garder les sources et les rapports hors du dépôt. Les lignes du rapport ont
  des identifiants opaques, sans chemin, contenu ni empreinte du corpus ;
  les agrégats eux-mêmes restent destinés au poste de qualification.

## Protocole et définitions

Les annotations sont des intervalles UTF-8 demi-ouverts, vérifiés au chargement.
La passe TXT exécute `ProductionModel` puis `TxtSession::detect` et
`rewrite`, avec une session neuve par fichier et une graine reproductible.
Aucune revue n’est résolue avec la vérité terrain. Le résultat sépare export,
revue obligatoire, blocage de sûreté et erreur. Un blocage n’est ni une fuite
observée, ni un export propre. La passe n’évalue ni la revue manuelle ni les
coréférences interdocuments.

- **Détection** : égalité de classe et bornes pour l’exact ; intersection
  dans la même classe, appariement biparti maximal un-à-un pour le partiel.
  TP = appariements, FP = prédictions non appariées, FN = gold non apparié.
  Les revues ne sont pas assimilées à des masquages automatiques. Micro :
  sommer les comptes ; macro : moyenne par classe, métriques sans dénominateur
  exclues et affichées n/a. Aucun F1 ne constitue une probabilité d’absence de fuite.
- **Résidu** : mention gold dont l’emplacement source n’est pas intégralement
  remplacé par du texte différent, uniquement sur les sorties produites.
  Le comptage par provenance n’impute pas par erreur à A l’alias légitime de B.
  C’est un proxy conservateur au niveau de la mention annotée, pas une analyse
  de réidentification, de normalisation des surfaces ni des données omises à l’OCR.
  Les fragments non sensibles explicitement protégés sont contrôlés par les
  intervalles remplacés ; les faux positifs de détection sont comptés séparément.
- **Identité** : les paires annotées d’une même personne doivent réutiliser le
  même composant de l’alias (ex. prénom) ; les composants explicitement comparables
  pour des personnes différentes ne doivent pas être confondus. Les paires sans
  alias exact restent au dénominateur. Un cas d’homonymie exige la vraie revue.
  Ce petit jeu ne qualifie pas encore un résolveur général de coréférences.
- **Restauration** : égalité UTF-8 avec le texte source et rechargement du snapshot
  du dictionnaire avec mêmes associations. Ce test n’est pas une preuve DPAPI ;
  les suites Windows existantes restent la référence pour la persistance.
- **Performance** : chronomètre de chargement (contrôles inclus), détection
  (inférence + règles), réécriture, médiane et p95 ; processus neuf, cache disque
  non purgé ; premier document et résumés à chaud séparés. Sous Linux CPU
  utilisateur+système et RSS du processus ; sous Windows mesure de processus
  via le script CI. Aucun seuil bloquant sur les timings de runners hébergés.
- **Verdict** : les régressions d’un cas critique auparavant conforme et les
  échecs d’intégrité/traitement bloquent. Les baisses de qualité non critiques
  sont nommées, même si d’autres cases s’améliorent. Première mesure descriptive :
  pas de seuil de rappel arbitraire. Une comparaison PASS signifie pas de nouveau
  défaut mesuré, pas disparition des lacunes de la référence.

Les rapports publics ne contiennent ni valeurs d’entités ni texte source,
ni alias/dictionnaires. Seuls agrégats, catégories, identifiants synthétiques
et provenance technique sont archivés. Le job ne publie aucun exécutable et
ne reçoit aucun chemin privé. On limite le jeton à la lecture ; le Job Summary
remplace le commentaire automatique mutateur.

## Couverture et suite de qualification

| Existant audité | Réutilisé / manque |
|---|---|
| M2B (85 dev/35 holdout), sondes M3A/M4E, cas de régression TXT | Annotations historiques et APIs de production réutilisées. Étendre les golds indépendants FR/juridique/identité et leur équilibre par domaine. |
| `gliner-bench` | Latences/empreintes pour l’adaptateur brut ; distinguer ce score de la décision de production. |
| `research/ocr-benchmark`, `pdf_compat_ocr`, qualification Windows LPAC et `pdfium_geometry_score` | Bancs existants non remplacés. Les cas « OCR-text » et « Tables-text » mesurent la pseudonymisation de texte seulement, pas les pixels ni l’affectation des cellules. |
| Tests d’interface, restauration, DPAPI, IPC | Inchangés. Ne pas déduire une garantie LPAC d’un résultat TXT. |

Prochaine extension : faire converger les bancs existants sur les rapports M7 en
lançant le parcours PDF Windows réellement confiné. Sur golds indépendants,
calculer les distances de Levenshtein caractères et mots (CER/WER =
insertions + suppressions + substitutions / taille du gold, NFC et politique
d’espaces fixées), noter l’affectation correcte, erronée et non tentée par cellule,
et mesurer les entités critiques de la page originale jusqu’à l’export
pseudonymisé. Ne jamais comptabiliser l’abstention comme une attribution
correcte et ne jamais compter une page rendue comme une page exhaustivement lue.
Conserver benchmark raster Linux et LPAC Windows dans des séries distinctes.

Pour l’historique, archiver les JSON par couple de SHA dans les runs Actions.
Les modèles, systèmes et partitions différents ne peuvent pas alimenter la
même série de performances. L’indépendance d’un nouveau corpus demande de
séparer les familles de documents dès la création, puis de geler les annotations
avant d’examiner les résultats. Avant de fixer des seuils, mesurer variabilité
et intervalles par bootstrap **de documents** et publier les effectifs par classe.

Voir [étude des sources externes](external-sources.md).

[Première baseline TXT](first-baseline.md). Le job Windows existant archive
aussi les agrégats de sa qualification géométrique LPAC. Les contrôles
bloquants de la géométrie restent ceux du scoreur d’origine (y compris les
mauvaises associations numériques et les fausses grilles). L’adaptateur M7
expose les comptes à côté du CER/WER **historique** Linux, sans fusionner les
séries. Ces artefacts ne contiennent ni projection Markdown de document ni
binaire.

## Campagnes externes

Le manifeste [externe](external-corpora.json) et son adaptateur unique
conservent les partitions officielles, vérifient taille et SHA-256 avant
conversion, valident les offsets UTF-8 et documentent les classes omises.
Le JSON matérialisé et les sorties locales de Presidio ne doivent pas entrer
dans Git. Les statistiques agrégées seules peuvent être publiées.

```sh
python -m pip install 'pyarrow==26.0.1'
python benchmarks/m7/external_corpora.py --fetch --datasets gretel-fr-finance fr-pii-bench openpii-fr --profile baseline --cache /tmp/m7-public-cache --output /tmp/m7-public.json --stats /tmp/m7-public-counts.json
cargo run --release --locked -p anonym-core --features native --example m7_qualification -- run full /tmp/m7-public.json MODEL_DIR ORT_FILE /tmp/m7-pc.json /tmp/m7-pc.md
# Dans un venv de recherche Python 3.12 séparé :
python -m pip install -r benchmarks/m7/presidio-requirements.txt
python benchmarks/m7/presidio_fr.py /tmp/m7-public.json /tmp/m7-ps.json
python benchmarks/m7/compare_engines.py --corpus /tmp/m7-public.json --pseudocraft /tmp/m7-pc.json --presidio /tmp/m7-ps.json --json /tmp/m7-cmp.json --markdown /tmp/m7-cmp.md
```

- **À chaque PR** : 96 textes externes (48 finance Gretel et 48 juridiques
  FR-PII-Bench), déterministes, sur le candidat et sa référence, dans un
  rapport séparé du corpus critique interne. Pas de téléchargement OpenPII
  de 1 Go pour chaque PR.
- **Hebdomadaire / avant release** : profil `full` de la tâche GitHub Actions
  M7, à lancer manuellement avant de publier une version. Elle ajoute la
  partition FR d’OpenPII, vérifie les sources du cache et archive uniquement
  les rapports. La première campagne locale `baseline` est une photographie
  intermédiaire (2 400 OpenPII + 743 autres). Le calendrier GitHub s’active
  quand le workflow est sur la branche par défaut.
- **Presidio** : stock FR CPU et spaCy `fr_core_news_md`, sans règles adaptées
  après lecture des résultats. Rapport sur la taxonomie complète (les catégories
  non couvertes comptent comme telles) et sur les classes partagées. Le
  texte, les labels gold et les identifiants ne sont pas communiqués à un
  service externe ; le modèle ne reçoit que le texte. Le fichier de transit
  contient des offsets et reste local. Comparer les résidus de provenance
  seulement si les octets redigés par Presidio concordent avec la projection
  de ses intervalles ; sa redaction n’est pas réversible.
- **Surface visible** : en complément du contrôle par provenance, PseudoCraft
  cherche la valeur annotée entière dans le texte effectivement produit, avec
  insensibilité à la casse et frontières Unicode. Ne pas attribuer à A un alias
  émis pour B si la correspondance est entièrement dans la plage remplacée de B.
  Ce compte ne couvre ni les fuites partielles, ni les variantes de ponctuation
  ou d’accent, ni le risque de réidentification. Rapporter séparément les
  blocages et les sorties réellement produites.
