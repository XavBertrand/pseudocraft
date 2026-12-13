# PseudoCraft Core V2 — premier jalon

Référence historique gelée : `02b698c3ee0b527964795bfaa88ba7e6f7cff5a7`.
Le socle est indépendant de l'application. Aucun changement de moteur, de
modèle, de seuil, de schéma, de garde, d'oracle ou de critère d'acceptation.

## Boucle de développement

Depuis la racine (Rust 1.95 et Python 3, bibliothèque standard) :

```sh
python3 -B benchmarks/core-v2/run.py
```

Le script vérifie les six dossiers du manifeste v2, exécute les tests et
produit `target/core-v2/benchmark.json`. Le script n'utilise ni ONNX Runtime,
ni Tauri, ni Windows, ni GLiNER2. Pour un cache Cargo neuf, provisionner
une seule fois les dépendances épinglées du **seul** benchmark (pas le
workspace historique) :

```sh
cargo fetch --locked --manifest-path tools/engine-v2-bench/Cargo.toml
```

Toutes les compilations de la boucle utilisent ensuite `--offline --locked`.
Le crate métier n'a aucune dépendance externe. Le mode `replay` omet l'archive
historique Windows, le mode `compare` l'inclut pour référence :

```sh
cargo run --release --offline --locked --manifest-path tools/engine-v2-bench/Cargo.toml -- compare target/core-v2/corpus
```

Il s'agit des TXT canoniques, pas d'un test d'extraction PDF/OCR. La
qualification native complète reste une porte distincte aux jalons.

## Frontières et responsabilités

| Composant | Décision |
|---|---|
| Extraction TXT/PDF/OCR, application Tauri/React, stockage DPAPI, modèles | Conservés et non liés au nouveau crate. |
| GLiNER2 S2 n°2, projection, réconciliation NeMo | Conservés à la référence ; capture synthétique versionnée à la frontière avant intégration métier de PseudoCraft. |
| Géométrie, validation, identité, plan et revue | Contrats séparés dans `crates/pseudocraft-engine`. Au jalon 1, regroupement des géométries identiques en mentions non résolues, sans attribution. |
| Résolveur métier, règles d'admission, générateurs, garde final | À reconstruire ou extraire ultérieurement après preuve de leur utilité ; rien n'est contourné ni réactivé dans ce jalon. |
| Ancien moteur multi-chemins et état mutable partagé | Ne pas recopier dans le nouveau crate ; l'application historique continue de fonctionner comme avant. |
| Publication, réécriture, restauration, reprise historique | Conservées dans l'application. Le socle n'autorise aucun export et ne migre aucun dossier. |
| Oracle d'acceptation | Inchangé ; ouvert par le benchmark seulement après le traitement Core V2 du document. |

## Contrats de mesure

- Les coordonnées sont des intervalles UTF-8 semi-ouverts dans le TXT exact.
  Une observation garde son label natif, son score facultatif et sa provenance.
  Aucun score n'est comparé entre sources ou utilisé comme décision de sensibilité.
- Une mention regroupe des preuves sans être une identité. Une géométrie
  concurrente reste une obligation de revue. Les identités et remplacements sont
  des types distincts, pas une autorisation d'export. Le socle ne produit aucun
  rattachement ni remplacement.
- Les scores exacts comparent géométrie **et** catégorie, après une
  correspondance de labels limitée au métrique, sans changer l'entrée du moteur.
  Une correspondance exacte de catégories ne vaut pas protection. Une couverture
  est calculée par union des plages ; elle mesure des **plages candidates**,
  pas du texte effectivement remplacé. Un écart de borne peut être compté
  simultanément comme faux positif exact et faux négatif exact.
- Les mesures non exécutées (admission métier, gestes, export, restauration,
  résultats après revue synthétique) sont `null`, pas zéro, ni réussies.
- Les preuves historiques d'exécution et le comparatif négatif sont archivés
  en JSON dans `tools/engine-v2-bench/reference/` (rapports agrégés synthétiques
  uniquement). Les références épinglées anciennes ne sont pas renommées en
  `02b698c` et leurs chiffres Windows ne sont pas comparés à un temps Rust hors modèle.

## Provenance des rapports historiques

| Corpus | Campagne | Artefact de qualification |
|---|---|---|
| v1 | [49107302597](https://github.com/XavBertrand/pseudocraft/actions/runs/49107302597) | [16674243453](https://github.com/XavBertrand/pseudocraft/actions/runs/49107302597/artifacts/16674243453) |
| v2 | [49118686173](https://github.com/XavBertrand/pseudocraft/actions/runs/49118686173) | [16679621217](https://github.com/XavBertrand/pseudocraft/actions/runs/49118686173/artifacts/16679621217) |

Les deux infrastructures sont qualifiées, les deux verdicts produit sont
négatifs. Un document non exporté reste non qualifié ; aucune cellule sans
mesure ne devient un succès. Aucun document réel ni annotation privée n'entre
dans ces outils ou rapports.

## Capture initiale (séparée de la boucle rapide)

Le script compile un **test ponctuel** dans une copie jetable du commit gelé.
Il exige un cache Cargo provisionné pour ce commit, les trois fichiers
décompressés de [GLiNER2 FP32](https://github.com/XavBertrand/pseudocraft/releases/tag/models-gliner2-fp32-v1)
et la bibliothèque Linux x64 épinglée d'ONNX Runtime 1.24.3. Les hashes et
tailles sont vérifiés avant l'inférence. Aucun chargement de Qwen.

```sh
mkdir -p benchmarks/core-v2/captures
bash benchmarks/core-v2/capture_s2.sh . /chemin/gliner2-fp32 /chemin/libonnxruntime.so.1.24.3 \
  benchmarks/core-v2/captures/s2-acceptance-v2.json
```

Le test capture les candidats natifs et leur projection S2 n°2, les entités
après réconciliation NeMo (entrée commune de la frontière métier) et les
preuves typées. Pour le moteur historique il repasse les mêmes observations
sérialisées dans le chemin de rejeu, à dictionnaire vide et sans choix
humain. Les écarts de géométrie, de preuve, de rapport et de plan empêchent
la production de la capture. Le résultat historique reporté par la boucle
rapide correspond à cette mesure, pas à une réexécution silencieuse du moteur.

Pour recalculer la preuve historique depuis une capture déjà écrite, sans
fichiers modèle ni bibliothèque d'inférence :

```sh
bash benchmarks/core-v2/capture_s2.sh --replay . benchmarks/core-v2/captures/s2-acceptance-v2.json
```

### État de la preuve

Les contrôles du crate et du comparateur passent hors ligne ainsi que la
reproduction du corpus. L'inférence réelle et la parité sur les six cas
restent à exécuter : le cache du moteur historique ne contient pas les
versions verrouillées de `jobserver`, `pcre2` et `pcre2-sys`. Le modèle
FP32 et la bibliothèque ONNX Runtime documentés ont été vérifiés. Aucun
fichier de capture de substitution n'est livré ; la boucle refuse de produire
un rapport en l'absence de la vraie capture. Aucun temps de rejeu sur les six
dossiers ni aucune mesure de gain métier n'est revendiqué.
