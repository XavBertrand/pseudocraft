# M6C.4 : qualification du repère de lecture sous Windows

Comparatif entre le [diagnostic initial](RAPPORT-WINDOWS.md) (`dd82063`, [run initial](https://github.com/XavBertrand/pseudocraft/actions/runs/47556130250)) et `9f79ae6` ([Windows 2022, vrai IPC et benchmark](https://github.com/XavBertrand/pseudocraft/actions/runs/47560256558)). La [matrice LPAC](https://github.com/XavBertrand/pseudocraft/actions/runs/47560191822) Windows 2022/2025 est verte sur `08f9289` ; le correctif Rust suivant ne touche ni au worker ni à son confinement. Les 20 PDF d’origine ont été rejoués sans changer leurs annotations de lignes, colonnes et valeurs. Pour l’appariement spatial de la page tournée, le scoreur emploie la boîte de référence déjà annotée dans le repère logique ; aucune réaffectation des cellules attendues.

## Corpus initial : 20 PDF et 22 pages

| Indicateur | Avant | Après |
| --- | ---: | ---: |
| PDF examinés / pages analysées | 20/20 ; 22/22 | 20/20 ; 22/22 |
| Grilles exactes parmi les tableaux attendus | 5/21 | 6/21 |
| Cellules exactes parmi les cellules attendues | 50/317 | 61/317 |
| Fragments retrouvés, y compris hors grille | 157/299 | 157/299 |
| Valeurs dans la bonne cellule | 19/113 | 22/113 |
| Valeurs incorrectes ou supplémentaires dans une grille émise | 3 | 0 |
| Tableaux sans grille correspondante | 15/21 (71,4 %) | 15/21 (71,4 %) |

Sur les seules pages natives : **5/12 → 6/12** grilles exactes, **146/157** fragments inchangés, **19/53 → 22/53** valeurs bien affectées, **6/12** abstentions inchangées. Sur la page à 90° qui posait problème : **11/11** fragments conservés et **0/3 → 3/3** valeurs bien placées. Après correction, les six grilles émises correspondent chacune à une topologie de référence ; aucun tableau sans correspondant n’est émis. Le corpus comprend huit tableaux scannés, sans OCR à ce jalon. L’abstention n’est pas assimilée à une reconstruction.

## Lot indépendant : 5 PDF, 5 pages

Les quatre cas composant une rotation de page (0°, 90°, 180°, 270°), une CropBox décentrée, une translation et une échelle non uniforme donnent chacun la grille et les valeurs attendues. Le cinquième, avec une valeur tournée localement, conserve les **6/6** fragments mais n’émet pas de grille. Bilan séparé : **4/5** grilles exactes, **24/30** cellules exactes, **30/30** fragments, **8/10** valeurs à leur cellule, **0** valeur incorrecte, **1/5** abstention. Aucun score avant sur ce lot nouveau. La CI exige que toutes les pages soient notées et qu’aucune valeur incorrecte ou supplémentaire ne soit placée dans une cellule.

## Performances

Par document, diagnostic seul, sans le scoreur séparé ; données d’un run par version sur runners Windows 2022. P95 au rang le plus proche. CPU et mémoire du processus hôte seulement, pas des enfants LPAC ni de toute l’application.

| Indicateur | Avant (20 PDF) | Après (mêmes 20 PDF) | Lot indépendant (5 PDF) |
| --- | ---: | ---: | ---: |
| Temps écoulé p50 / p95 | 243 / 404 ms | 221 / 309 ms | 217 / 223 ms |
| CPU utilisateur p50 / p95 | 31,25 / 46,88 ms | 15,63 / 62,50 ms | 15,63 / 46,88 ms |
| CPU noyau p50 / p95 | 31,25 / 62,50 ms | 31,25 / 62,50 ms | 15,63 / 31,25 ms |
| Mémoire maximale (working set hôte) | 6,99 Mio | 7,18 Mio | 6,36 Mio |

Les temps sont descriptifs, sans preuve de gain causal entre deux runners. Le changement de repère est une permutation et/ou une inversion des coordonnées entières existantes, sans nouvelle quantification.

## Limites et décision

Le formulaire imbriqué ne restitue toujours pas les 11 fragments attendus ; il n’émet pas de grille. L’énumération des enfants et la composition des matrices ne suffisent pas à établir la visibilité d’une occurrence (clips hérités, groupes, occlusions). Voir [le verrou et le périmètre d’une future qualification](../../../docs/pdfium-geometry-ipc.md#repère-de-lecture-et-formulaires-imbriqués). Aucune transcription ni PDF privé n’a été publié. Aucun changement de production, pas de fusion ni démarrage M6D. Les essais WSL et PDF réels restent distincts de cette qualification synthétique.
