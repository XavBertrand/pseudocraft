# C11: suivi local des décisions résiduelles

Point de départ public : `deb86a016ea0e495def94a0f31a12086b5bd2c55`. Le moteur mesuré dans le rapport Codex est `dcce46571d4963c81231e87c7fb8ba313ba0e6b4`, le commit précédent ne différant que par la documentation ajoutée à `deb86a0`.

- Un nom complet créé explicitement peut proposer un prénom ou patronyme déjà détecté lorsque le rôle local est corroboré. Le groupe réclame toujours une confirmation. Les formes sont rendues séparément, sans assimiler les personnes portant le même patronyme. Les conflits locaux ou documentaires bloquent les liens concernés, et aucun lien dérivé ne devient une ancre.
- La recomposition ascendante traite deux composantes typées disjointes dans un champ d'identité complète explicite et borné. Les autres cadres restent inchangés, notamment lorsqu'une coordination, une préposition, une fin de ligne ou une autre donnée sensible se trouve entre les composantes ou empiète sur elles.
- Cinq apparitions synthétiques parasites sont écartées sur deux preuves de contexte étroites : champ administratif de canal de transmission et expression de qualité/fonction générique délimitée. La règle ne se déclenche pas sur un vrai contact, un identifiant indépendant, une plage mixte ou une valeur inconnue.

## Comparer sans inférence

Le rejeu dépend du TXT exact et de la capture scellée déjà disponible **sur le poste**. Il ne compile que le banc Rust et n'ouvre ni modèle ni application. Les rapports et leur liaison restent d'abord sur le poste, hors dépôt (dossier privé 0700, fichiers privés 0600). Ne partager que les rapports agrégés `report-*.json`, jamais le TXT, le scénario, la fiche, le fichier `.binding.json` ou la capture.

Sur une copie propre de chacun des SHA, avec `SOURCE` pointant sur le TXT exact :

```bash
OUT=$(mktemp -d "$HOME/dataset2/c11-residual.XXXXXX")
CAPTURE="$HOME/dataset2/c11-reference-locale/acquisition/capture.json"
SEED=$(printf '2a%.0s' {1..32})
bash scripts/c11-pilot-local.sh audit "$SOURCE" "$CAPTURE" "$OUT/report-audit.json" "$SEED"
```

Pour rejouer, depuis le nouveau SHA, le scénario que Codex avait lié au SHA mesuré :

```bash
REF=dcce46571d4963c81231e87c7fb8ba313ba0e6b4
SCENARIO="$HOME/dataset2/c11-mission-codex/scenario-final-complete.json"
bash scripts/c11-pilot-local.sh scenario-from "$SOURCE" "$CAPTURE" "$SCENARIO" "$OUT/report-scenario.json" "$SEED" "$REF"
```

Le banc déduit les mêmes occurrences exactes à partir de la capture, de la graine et du SHA d'origine. Il ne modifie pas le scénario et échoue si une de ses occurrences n'existe plus exactement. Dans ce cas, le diagnostic statique reste exploitable, mais il n'y a **pas** de mesure appariée complète : ne pas effacer rétroactivement les actions de la référence. Pour comparer le préfixe avant les décisions résiduelles, préparer localement une copie du script limitée aux 13 premières actions et utiliser **ce même préfixe dans tous les bras**. Un préfixe non terminé vérifie le déroulement et le nombre de décisions en attente, pas la restauration d'une exportation complète.

La géométrie exacte garantit que l'on parle des mêmes octets, pas que la catégorie, le titulaire ou le coût humain sont validés. Refaire les mêmes vérifications indépendantes en cas de changement du plan. Séparer lignes Rust à l'ouverture, décisions du rejeu, gestes Windows et qualité du rendu. Le delta réel sur le dossier n'est pas déduit des témoins synthétiques.
