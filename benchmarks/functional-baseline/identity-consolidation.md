# Consolidation des identités S2

Cible de la PR locale `feature/identity-consolidation` vers `develop`. Base exacte `5c77d137caa3909d8e565eeed4e5fa2a2608487f`, intégration de la PR #52. Son arbre est identique à la tête `51761de1f9ab857a3aa4855f12329ad98de9327e`. Les rapports Terra locaux « Investigation ciblée : moteurs, identités et interface » et « Rapport de consolidation PseudoCraft » ont guidé l'inventaire. Leurs conclusions ont été vérifiées sur cette base.

## Comparaison reproductible

Le commit `13fbc24` contient uniquement le harnais et garde le code produit de `5c77d13`. Lancer les mêmes commandes à ce commit puis à la tête de la branche. Copier le rapport de référence avant de relancer, puisque le rejeu réécrit le même fichier.

```sh
python3 -B benchmarks/functional-baseline/corpus.py
python3 -B benchmarks/core-v2/run.py
PSEUDOCRAFT_IDENTITY_REPLAY="$PWD/target/core-v2" cargo test --offline --locked \
  -p anonym-core --features serde_json/float_roundtrip \
  --test identity_consolidation_replay -- --ignored
```

Le rapport est écrit dans `target/core-v2/identity-comparison.json`. Les [résultats par document](identity-consolidation-results.json) sont archivés avec les révisions mesurées. Le rejeu vérifie le SHA-256 `ac12d86e88c09a85245721f52731699e209a8e62f9ccfadf94ec86e1ffa5a6c9` de la capture décompressée, les empreintes des six TXT et les empreintes des annotations de la PR #52. Session vide, graine fixe, aucune nouvelle inférence, CPU et Qwen désactivé dans la capture. L'oracle intervient après la préparation pour prendre les mêmes décisions synthétiques que le harnais V2. Une identité incertaine reçoit un masque neutre. Un blocage produit reste dans le rapport, sans sortie ni mesure de restauration. Le rejeu mesure `TxtSession` et la réouverture du dictionnaire sérialisé. Le stockage natif, DPAPI, Windows et les gestes WebView2 demandent leurs contrôles dédiés.

Pour le bras historique, la projection nominative de la même capture fournit les événements GLiNER2 de personne et d'organisation à `detect_with_history` avec leurs bornes et scores pré-réconciliation. Seuls les labels nominatifs compatibles sont traduits. Le chemin historique conserve son admission, ses règles, son arbitrage, sa propagation et ses contrôles. Les trois demandes facultatives de relecture reçoivent `None`, faute d'observations communes. Les deux bras S2 reçoivent les mêmes entités finales et preuves NeMo, issues de ces mêmes observations projetées. La comparaison historique/S2 englobe ainsi les différences d'admission et de réconciliation déterministes. La comparaison S2 avant/après isole les changements de ce diff. Le bras historique est un contrefactuel GLiNER2 et ne mesure pas un binaire M7/M8 ou les propositions de la PR #46.

## Mécanismes retenus

| Mécanisme historique | Avant sur S2 | Décision |
| --- | --- | --- |
| Délimitation des titres dans `detection::refine` | Le repli sans Qwen pouvait présenter le titre et le nom ensemble dans la revue. | Réutiliser le lexique historique pour un `person_name` de repli, après les arbitrages existants. Exiger une forme nominative bornée et un séparateur horizontal sans tabulation. Conserver le titre dans le texte et présenter le nom en revue obligatoire. |
| `incompatible_full_names` | Le rapport NeMo arrivait avec une liste d'homonymes vide. | Rétablir l'abstention en cas de titres civils contradictoires pour les noms complets de la revue. Les deux occurrences gardent leur obligation de protection. |
| `reconcile_history` | La revue pouvait retrouver une graphie déjà enregistrée, avec peu d'aide pour une nouvelle graphie. | Proposer le propriétaire enregistré pour une nouvelle variante de nom complet admise en revue et corroborée selon les critères historiques. Les conflits et homonymes ne donnent pas de nouvelle proposition. Un rattachement explicite est requis. |
| `resolve_seeds`, `propagate`, `person_owners`, `organization_owners`, `AliasLists` | La bifurcation NeMo contourne ces étapes. Les erreurs d'admission d'une graine peuvent se propager à l'ensemble du document. | Laisser la propagation générale, les alias courts, les organisations et les liens automatiques hors de ce premier raccord. Le bras historique à observations communes montre 161 fausses fusions et 2 408 fragmentations avant revue. |
| `name_recovery` et récupération de noms | Le chemin NeMo contourne les recherches historiques et leurs relectures facultatives. | Conserver la délimitation et le rapprochement de graphies déjà observées. La récupération de mentions absentes exige une qualification distincte, avec les mêmes budgets et les mêmes observations supplémentaires. |
| `assign_report`, `assign`, `generate` | Le moteur attribue déjà les pseudonymes aux plages admises et aux décisions confirmées, avec réservations, collision et dictionnaire inverse. | Réutiliser ces fonctions. Le nouveau témoin interdocuments vérifie la même base de pseudonyme et deux chaînes émises distinctes pour restaurer exactement les deux graphies. |

Tests ajoutés sur des données fictives courtes. Titre avec espace insécable et formule juridique, refus de traiter plusieurs propriétaires comme un seul nom ou de franchir une tabulation, maintien de `UnmaskedCritical` sur une obligation inchangée, homonymes à titres contradictoires et variante interdocuments avec confirmation. La preuve historique de REG-04 reste indépendante. La capture ACC ne contient pas REG-04 et ce scénario Windows n'a pas été rejoué pour ce candidat.

## Bilan quantitatif

| Indicateur, six TXT ACC V2 | S2 develop | S2 candidat | Historique, projection nominative |
| --- | ---: | ---: | ---: |
| Détections exactes de catégorie et bornes | 555/692 | 576/692 | 593/692 |
| Plages sensibles géométriquement couvertes avant revue | 632/692 | 632/692 | 607/692 |
| Plages critiques géométriquement couvertes avant revue | 530/545 | 530/545 | 511/545 |
| Plages mixtes bloquantes | 32 | 11 | 0 |
| Décisions obligatoires à l'ouverture | 766 | 766 | 4 |
| Substitutions automatiques prévues | 12 | 12 | 623 |
| Paires automatiquement rattachées à juste titre | 0 | 0 | 5 734 |
| Fusions / fragmentations avant revue | 0 / 0 | 0 / 0 | 161 / 2 408 |
| Paires sans comparaison automatique possible | 80 463 | 80 463 | 18 197 |
| Sorties restaurées exactement, dictionnaire rouvert | 0/6 | 1/6 | 6/6 |
| Couverture effective sur les sorties produites | Non mesurée | 8/8 | 639/692 |
| Critiques non protégées / invariants préservés modifiés sur les sorties produites | Non mesurés | 0 / 0 | 2 / 0 |

Il y a 80 463 paires annotées. Les 10 paires d'ACC-05 sont sans propriétaire observé à l'export S2, car l'oracle choisit des masques neutres. Les valeurs nulles de comparaison automatique S2 correspondent à une absence de paires observables. Le bras historique confirme 604 paires de même propriétaire par les chaînes émises et le dictionnaire, avec 137 fusions, 13 fragmentations et 70 985 paires sans preuve suffisante. Les restitutions exactes de ce bras coexistent avec deux omissions critiques.

| Document | Plages mixtes avant → après | Décisions S2 | Issue S2 du candidat |
| --- | ---: | ---: | --- |
| ACC-01 | 15 → 3 | 241 | Reste en revue |
| ACC-02 | 12 → 6 | 360 | Reste en revue |
| ACC-03 | 1 → 1 | 147 | Reste en revue |
| ACC-04 | 2 → 1 | 5 | Reste en revue |
| ACC-05 | 1 → 0 | 7 | Export restauré exactement |
| ACC-06 | 1 → 0 | 6 | `UnmaskedCritical` à la résolution de revue |

Les 32 plages mixtes de départ viennent du repli sans Qwen. La délimitation résout 21 préfixes nominaux. Sur les onze plages restantes, neuf recouvrent plusieurs mentions sensibles (coordination, juxtaposition d'une personne et d'une organisation, ou traversée de prose). Les deux restantes englobent un contexte lexical distinct d'un titre civil reconnu, dont un préfixe d'organisation. ACC-06 atteint désormais le garde d'export. Le repli avait classé une référence métier annotée à préserver en `SensitiveData`. L'oracle demande sa conservation et le garde bloque. Il faut une désambiguïsation propre à une référence attestée pour avancer sur ce cas. Le harnais d'acceptation et les seuils existants restent en vigueur.

## État de qualification

Rust 1.95.0 et Python 3.12. La suite `anonym-core` passe avec 201 tests, puis 205 avec `native,nemo-replay`. Le rejeu public a été exécuté explicitement sur les deux révisions. Clippy strict passe sur le cœur et avec `native,nemo-replay`, ainsi que les 26 tests Python des harnais d’acceptation V1/V2. Le contrôle `nemo-live-s2,nemo-replay` s'arrête pendant la compilation de `llama-cpp-sys-2` car son générateur de liaisons ne trouve pas `libclang`.

Le changement local améliore les bornes et la possibilité d'export sous le garde existant. Il ne démontre ni une baisse des décisions, ni une amélioration des regroupements automatiques sur les actes longs. Les rapports V1/V2 de la PR #52 restent les références Windows existantes. La CI Windows, REG-04 natif et la campagne indépendante de confidentialité M7 du candidat restent à exécuter avant intégration produit. Le panel public suffit à reproduire ce bilan local, sans consulter Astra, VAL ou TEST.
