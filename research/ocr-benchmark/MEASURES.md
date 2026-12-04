# Résultats expérimentaux

## Synthétique : agrégats sur vérité terrain

| Moteur / pipeline | Pages OK / essayées | Champs exacts | CER | WER | Mots retrouvés | Mots accentués retrouvés | Adjacences d’ordre | Même ligne (tableaux) | Médiane indicative ms | Pic RSS Mio |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| Tess. PSM 3 | 12/12 | 57/80 | 25.3 % | 28.4 % | 78.5 % | 119/150 | 42/48 | 2/12 | 600 | 77 |
| Tess. + OSD | 12/12 | 64/80 | 7.3 % | 9.1 % | 96.4 % | 150/150 | 46/48 | 2/12 | 833 | 110 |
| Pile native | 12/12 | 61/80 | 38.3 % | 45.3 % | 67.9 % | 100/150 | 37/48 | 0/12 | 1201 | 233 |
| v6 small | 12/12 | 65/80 | 30.3 % | 42.9 % | — | — | — | — | 608 | 405 |
| v6 small + LCNet | 12/12 | 73/80 | 7.6 % | 14.9 % | — | — | — | — | 924 | 407 |
| v6 medium | 12/12 | 68/80 | 30.8 % | 37.4 % | — | — | — | — | 5025 | 718 |
| v6 medium + LCNet | 12/12 | 76/80 | 7.1 % | 9.6 % | 97.9 % | 149/150 | 45/48 | — | 3315 | 722 |
| Composition ONNX | 12/12 | 73/80 | 7.5 % | 14.9 % | — | — | — | — | 4457 | 1485 |
| Indra | 12/12 | 76/80 | 7.0 % | 8.4 % | 99.3 % | 150/150 | 46/48 | 0/12 | 2390 | 482 |
| OCRia (1 CPU) | 12/12 | 69/80 | 7.1 % | 9.4 % | 98.1 % | 150/150 | 46/48 | 4/12 | 1640 | 322 |
| PP-Structure V3 (CPU) | 12/12 | 64/80 | 7.6 % | 15.7 % | 89.4 % | 135/150 | 44/48 | 7/12 | 13688 | 1531 |

Un tiret indique une mesure non effectuée ou non applicable, pas un score nul. La colonne « même ligne » concerne le texte plat, pas la grille HTML (voir les annexes). Champs stricts (casse comprise) sauf relevé PaddleX officiel sans distinction de casse ; voir les JSON et notes d’adaptateur pour les champs supplémentaires. Pour les CLI, l’appel comprend un redémarrage du processus ; pour v6, la colonne temps est le banc chaud, poids déjà chargés. On ne compare pas ces chiffres comme s’ils couvraient le même chemin.

### Détail synthétique par document (champs exacts / attendus)

| Cas | Tess. PSM 3 | Tess. + OSD | Pile native | v6 small | v6 small + LCNet | v6 medium | v6 medium + LCNet | Composition ONNX | Indra | OCRia (1 CPU) | PP-Structure V3 (CPU) |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| clean | 3/4 | 3/4 | 4/4 | 4/4 | 4/4 | 4/4 | 4/4 | 4/4 | 4/4 | 3/4 | 4/4 |
| columns | 8/8 | 8/8 | 8/8 | 8/8 | 8/8 | 8/8 | 8/8 | 8/8 | 8/8 | 8/8 | 4/8 |
| degraded | 3/4 | 3/4 | 4/4 | 2/4 | 2/4 | 3/4 | 3/4 | 2/4 | 4/4 | 4/4 | 2/4 |
| en-columns | 8/8 | 8/8 | 8/8 | 8/8 | 8/8 | 8/8 | 8/8 | 8/8 | 8/8 | 8/8 | 4/8 |
| left270 | 0/4 | 4/4 | 0/4 | 0/4 | 4/4 | 0/4 | 4/4 | 4/4 | 4/4 | 4/4 | 4/4 |
| merged | 9/12 | 9/12 | 10/12 | 11/12 | 11/12 | 11/12 | 11/12 | 11/12 | 11/12 | 9/12 | 11/12 |
| mixed | 3/4 | 3/4 | 4/4 | 4/4 | 4/4 | 4/4 | 4/4 | 4/4 | 4/4 | 4/4 | 4/4 |
| right90 | 3/4 | 3/4 | 0/4 | 4/4 | 4/4 | 4/4 | 4/4 | 4/4 | 4/4 | 4/4 | 4/4 |
| ruled | 9/12 | 9/12 | 10/12 | 10/12 | 10/12 | 11/12 | 11/12 | 10/12 | 11/12 | 9/12 | 11/12 |
| skew4 | 2/4 | 2/4 | 4/4 | 4/4 | 4/4 | 4/4 | 4/4 | 4/4 | 4/4 | 3/4 | 4/4 |
| unruled | 9/12 | 9/12 | 9/12 | 10/12 | 10/12 | 11/12 | 11/12 | 10/12 | 10/12 | 10/12 | 8/12 |
| upside180 | 0/4 | 3/4 | 0/4 | 0/4 | 4/4 | 0/4 | 4/4 | 4/4 | 4/4 | 3/4 | 4/4 |

### Détail synthétique par document (CER / WER)

| Cas | Tess. PSM 3 | Tess. + OSD | Pile native | v6 small | v6 small + LCNet | v6 medium | v6 medium + LCNet | Composition ONNX | Indra | OCRia (1 CPU) | PP-Structure V3 (CPU) |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| clean | 0.3 % / 1.8 % | 0.3 % / 1.8 % | 0.0 % / 0.0 % | 0.0 % / 0.0 % | 0.0 % / 0.0 % | 0.0 % / 0.0 % | 0.0 % / 0.0 % | 0.0 % / 0.0 % | 0.0 % / 0.0 % | 0.3 % / 1.8 % | 0.0 % / 0.0 % |
| columns | 58.1 % / 63.2 % | 58.1 % / 63.2 % | 32.4 % / 47.4 % | 58.1 % / 63.2 % | 58.1 % / 63.2 % | 58.1 % / 63.2 % | 58.1 % / 63.2 % | 56.8 % / 63.2 % | 59.8 % / 65.8 % | 58.1 % / 63.2 % | 58.9 % / 63.2 % |
| degraded | 0.3 % / 1.8 % | 0.3 % / 1.8 % | 1.0 % / 8.8 % | 6.6 % / 66.7 % | 6.6 % / 66.7 % | 1.5 % / 15.8 % | 1.5 % / 15.8 % | 6.6 % / 66.7 % | 0.0 % / 0.0 % | 0.0 % / 0.0 % | 6.4 % / 71.9 % |
| en-columns | 0.0 % / 0.0 % | 0.0 % / 0.0 % | 29.6 % / 54.5 % | 59.3 % / 60.6 % | 59.3 % / 60.6 % | 59.3 % / 60.6 % | 59.3 % / 60.6 % | 59.3 % / 60.6 % | 59.3 % / 60.6 % | 59.3 % / 60.6 % | 59.7 % / 60.6 % |
| left270 | 90.9 % / 100.0 % | 0.0 % / 0.0 % | 96.7 % / 100.0 % | 78.3 % / 100.0 % | 0.0 % / 0.0 % | 83.9 % / 100.0 % | 0.0 % / 0.0 % | 0.0 % / 0.0 % | 0.0 % / 0.0 % | 0.0 % / 0.0 % | 0.3 % / 1.8 % |
| merged | 10.9 % / 14.6 % | 10.9 % / 14.6 % | 53.6 % / 56.1 % | 0.4 % / 2.4 % | 0.4 % / 2.4 % | 0.7 % / 2.4 % | 0.7 % / 2.4 % | 0.4 % / 2.4 % | 0.4 % / 2.4 % | 1.1 % / 7.3 % | 0.4 % / 2.4 % |
| mixed | 0.3 % / 1.7 % | 0.3 % / 1.7 % | 0.0 % / 0.0 % | 0.0 % / 0.0 % | 0.0 % / 0.0 % | 0.0 % / 0.0 % | 0.0 % / 0.0 % | 0.0 % / 0.0 % | 0.0 % / 0.0 % | 0.0 % / 0.0 % | 0.0 % / 0.0 % |
| right90 | 0.3 % / 1.8 % | 0.3 % / 1.8 % | 96.2 % / 100.0 % | 74.0 % / 87.7 % | 0.0 % / 0.0 % | 69.6 % / 86.0 % | 0.0 % / 0.0 % | 0.0 % / 0.0 % | 0.0 % / 0.0 % | 0.0 % / 0.0 % | 0.0 % / 0.0 % |
| ruled | 12.2 % / 16.7 % | 12.2 % / 16.7 % | 45.6 % / 44.4 % | 0.8 % / 5.6 % | 0.8 % / 5.6 % | 0.8 % / 2.8 % | 0.8 % / 2.8 % | 0.8 % / 5.6 % | 0.4 % / 2.8 % | 1.3 % / 8.3 % | 0.4 % / 2.8 % |
| skew4 | 1.0 % / 5.3 % | 1.0 % / 5.3 % | 1.8 % / 10.5 % | 0.0 % / 0.0 % | 0.0 % / 0.0 % | 0.0 % / 0.0 % | 0.0 % / 0.0 % | 0.0 % / 0.0 % | 0.0 % / 0.0 % | 0.3 % / 1.8 % | 0.0 % / 0.0 % |
| unruled | 35.0 % / 25.0 % | 35.0 % / 25.0 % | 16.9 % / 22.2 % | 0.8 % / 5.6 % | 0.8 % / 5.6 % | 0.8 % / 2.8 % | 0.8 % / 2.8 % | 0.8 % / 5.6 % | 0.8 % / 5.6 % | 0.8 % / 5.6 % | 1.3 % / 11.1 % |
| upside180 | 89.3 % / 100.0 % | 0.3 % / 1.8 % | 78.4 % / 100.0 % | 76.1 % / 100.0 % | 0.0 % / 0.0 % | 84.7 % / 100.0 % | 0.0 % / 0.0 % | 0.0 % / 0.0 % | 0.0 % / 0.0 % | 0.3 % / 1.8 % | 0.0 % / 0.0 % |

## Pièces privées : agrégats sans contenu

Cellules : nombre de mots émis / recouvrement exact de la couche texte existante. Le dénominateur est un nombre de mots (avec répétitions, normalisés), jamais une vérité terrain des scans. Aucun relevé de noms, valeurs, images ou texte des pièces ne figure dans les sorties publiées.

| Doc | Pages | Pages avec texte / image | Tess. PSM 3 | Tess. + OSD | Pile native | v6 small brut | v6 small + LCNet | Indra | OCRia |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| D01 | 1 | 0 / 1 | 522 / — | 522 / — | 566 / — | 578 / — | 578 / — | 594 / — | 581 / — |
| D02 | 1 | 0 / 1 | 119 / — | 119 / — | — | 118 / — | 114 / — | 98 / — | 104 / — |
| D03 | 1 | 0 / 1 | 258 / — | 258 / — | — | 242 / — | 242 / — | 240 / — | 240 / — |
| D04 | 2 | 0 / 2 | 375 / — | 375 / — | — | 335 / — | 335 / — | 350 / — | 344 / — |
| D05 | 1 | 0 / 1 | 374 / — | 374 / — | 387 / — | 400 / — | 400 / — | 409 / — | 398 / — |
| D06 | 4 | 4 / 1 | 1053 / 93.6 % | 1053 / 93.6 % | — | 1046 / 94.4 % | 1046 / 94.4 % | 1061 / 98.0 % | 1066 / 99.1 % |
| D07 | 9 | 0 / 9 | 2332 / — | 2332 / — | — | 2437 / — | 2366 / — | 2427 / — | 2363 / — |
| D08 | 7 | 0 / 7 | 2099 / — | 2099 / — | — | 2000 / — | 2020 / — | 2050 / — | 2025 / — |
| D09 | 7 | 7 / 7 | 2258 / 83.2 % | 2258 / 83.2 % | — | 2459 / 95.8 % | 2459 / 95.8 % | 2507 / 99.8 % | 2495 / 99.7 % |
| D10 | 2 | 2 / 2 | 824 / 94.8 % | 824 / 94.8 % | — | 800 / 97.2 % | 800 / 97.2 % | 808 / 99.4 % | 804 / 99.5 % |

Le fichier [private-aggregate.json](private-aggregate.json) contient les compteurs, temps par document et éventuels refus. Pondérer les scores par le volume n’en fait pas une mesure annotée. Pour un moteur qui choisit de conserver une couche texte, un bon recouvrement est attendu mais ne renseigne pas sur ce qui manque dans les images.
