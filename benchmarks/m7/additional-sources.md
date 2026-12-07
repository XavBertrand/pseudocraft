# PII-Bench (Shen et al.), diagnostic en valeurs typées

[Carte de données CC BY 4.0](https://huggingface.co/datasets/shenhao/PII-Bench) et
[dépôt auteur](https://github.com/shenhao-stu/PII-Bench). On épingle la
révision GitHub `b28c1345d8264b08510d8fba4528cbd70a4bbe24`, release nettoyée
v1.1 ; elle n’est ni la configuration `paper_exact` ni PII-INDEXBENCH.
Les données sont en anglais, orientées requêtes/échanges plutôt que documents
juridiques français. Elles ne calibrent aucun seuil de M7.

| Partition | Requêtes | Descriptions exactes distinctes | Rôle |
|---|---:|---:|---|
| single | 1 214 | 607 | Deux requêtes par description à sujet unique |
| multi | 1 228 | 614 | Deux requêtes par description à deux sujets |
| hard | 200 | 200 | Les 200 descriptions sont déjà dans single/multi |
| distract | 200 | 200 | Dialogues à plusieurs sujets, distincts des précédents |

Les partitions ont été téléchargées et vérifiées. `inventory` affiche
uniquement les effectifs et les catégories. `prepare` conserve une description
par couple de requêtes en vérifiant l’identité de leurs valeurs de référence ;
`hard` n’est pas recompté. Il reste 1 421 descriptions. Aucun texte source ni
prédiction individuelle ne doit être ajouté au dépôt ou à un artefact CI.

## Exécuter localement

Depuis la racine du dépôt, sur un poste autorisé à récupérer les corpus publics :

```sh
ROOT=/tmp/m7-pii-bench
mkdir -p "$ROOT"
REV=b28c1345d8264b08510d8fba4528cbd70a4bbe24
for s in single multi hard distract; do
  curl -fL "https://raw.githubusercontent.com/shenhao-stu/PII-Bench/$REV/data/cleaned/pii_$s.jsonl" -o "$ROOT/pii_$s.jsonl"
done
python benchmarks/m7/additional_sources.py inventory "$ROOT" "$ROOT/inventory.json"
python benchmarks/m7/additional_sources.py prepare "$ROOT" "$ROOT/input.json"
python benchmarks/m7/additional_sources.py score "$ROOT" "$ROOT/counts.json" \
  --predictions "$ROOT/engine-spans.json"
```

Le dernier fichier d’entrée doit contenir exactement les ID préparés et
des prédictions sous le schéma
`{version:1, engine:"nom-local", cases:[{id, entities:[{start,end,category}]}]}`
(intervalles d’octets UTF-8). Le fichier préparé n’a **aucun intervalle gold**
et ne doit jamais être envoyé au scoreur NER de M7. Cet adaptateur n’exige
aucune dépendance Python externe ; ce n’est pas une dépendance du produit.

## Métrique, exclusions et limites

Chaque couple (catégorie M7, valeur normalisée NFC/casse/espaces) unique est
retrouvé si une prédiction découpée dans le texte d’origine donne exactement
ce couple. Seules 20 étiquettes fines ont un mappage explicite ; on compte les
autres séparément, sans assimiler un identifiant générique à un NIR ou les
mesures numériques à des valeurs sensibles de PseudoCraft. Dénominateurs
mappés : 2 658 (single), 4 497 (multi), 5 739 (distract). Ce calcul est un
rappel **de valeurs typées**, pas un rappel d’occurrences, un F1 NER, un score
de confidentialité ou une reproduction de l’article. En particulier, il
écrase les valeurs répétées à travers les sujets : il ne qualifie ni
l’attribution au sujet (partie de Task 1), ni la pertinence à la requête
(Task 2), ni le masquage sélectif (Task 3). Les compléments non annotés ne
sont pas comptés comme faux positifs.

Le scoreur a été exercé avec les quatre fichiers authentifiés et une prédiction
de contrôle : une seule valeur retrouvée, aucun contenu individuel dans le
rapport. Aucune mesure du moteur de production sur cette série n’est annoncée
ici ; le protocole public M7 sur corpus francophones reste distinct.
