# M6C : lot synthétique indépendant pour grilles natives

Sept cas annotés manuellement avant lecture de l'algorithme. Le lot opère à l'interface « traits + fragments positionnés » : il ne teste pas l'interprétation d'un PDF par PDFium, le passage par LPAC, la reconnaissance de texte, ni la conversion de référentiel si elle appartient à l'appelant. La fixture tournée fournit à la fois le référentiel normalisé utilisé par le moteur et un jumeau géométrique brut pour tester cette conversion lorsqu'elle est disponible.

```bash
python holdout.py
python score.py chemin/vers/predictions.json > scores.json
```

Entrée géométrique : points PDF à origine haut-gauche ; `strokes` contient des couples de points, `runs` des couples bbox/texte affiché (l'indice est l'identité stable de l'occurrence). `native_coverage_proved` sépare une cellule vide confirmée d'une région dont le contenu ne peut pas être attesté. Toutes les valeurs sont inventées, y compris les libellés accentués et montants signés, décimaux ou avec espace fine.

| Cas | Ce qui doit être reconnu | Ce qui doit rester littéral |
| --- | --- | --- |
| Deux tables au même niveau | Deux grilles distinctes de 2 × 2 | L'annexe hors grille |
| Fusions attestées | Une cellule sur trois colonnes et une cellule sur deux lignes ; un fragment multiligne associant deux runs ; une cellule vide attestée | Rien |
| Couverture non prouvée | Préserver le statut de cellule inconnue ; à défaut, s'abstenir sur toute la grille | Si abstention, tous les fragments |
| Règle intérieure interrompue | Ne pas présenter l'interruption comme une fusion | Tous les fragments |
| Nombre posé à cheval sur un séparateur | Ne pas attribuer arbitrairement le nombre à une cellule | Tous les fragments, nombre entier compris |
| Prose et formulaire alignés | Aucune grille | Tous les fragments |
| Page à quart de tour, coordonnées normalisées | La même grille 2 × 2 dans le référentiel affiché | Rien |

**Dénominateurs** : 7 cas, 5 grilles cibles (4 si l'abstention expressément admise se produit), 22 cellules cibles, 37 occurrences de texte et 5 nombres attendus dans une cellule. Le lot compte aussi les faux tableaux, les occurrences perdues/dupliquées, les montants laissés en littéral et ceux attribués à une mauvaise cellule. Un repli admissible peut satisfaire un garde de sécurité, mais n'ajoute ni grille ni cellule exacte au score.

Le score associe les boîtes de table avec un recouvrement minimum de 0,5, puis exige les axes, nombres de lignes/colonnes, ancres, spans et listes d'indices exacts pour mesurer la qualité. Une boîte appariée ne prouve donc pas la topologie. Les cas du lot ne se chevauchent pas, donc l'appariement glouton est suffisant ici. Un moteur de production ne reçoit jamais les réponses annotées ni les règles d'abstention spécifiques au lot.

Empreinte SHA‑256 figée de `holdout.json` : `abbe188536dfa10476593780672d7352a5a4d4ecb24477005c6beac1f9b91029`.
