# M6A : résultats, limites et décision

**Je recommande un pipeline hybride à priorité géométrique, avec repli littéral.** Garder PDFium et OCRS/PP-OCRv5/LCNet. Les traits vectoriels ou raster donnent des cellules fiables sur les grilles clairement attestées. Les alignements sont utiles mais ne prouvent pas qu'une page contient un tableau. SLANet+ est le candidat de seconde intention pour la structure d'une zone déjà délimitée ; ne pas mettre DocLayoutV3 sur chaque page.

## Protocole et métriques

- Corpus principal : **11 PDF, 12 pages, 12 tableaux, 190 cellules**. Sept tableaux natifs sur sept pages dont une négative, cinq tableaux scannés, quarts de tour 0/90/180/270, factures et relevés inventés, bulletin fictif, deux tableaux voisins, entêtes fusionnées, cellules multilignes et vides, continuation sur deux pages. Celle-ci est mesurée par page, sans couture automatique.
- Lot de résistance séparé : **4 PDF, 4 pages, 3 tableaux, 55 cellules**. Inclinaison de 3°, ligne interrompue, table native avec vides et continuation, formulaire aligné qui n'est pas un tableau. Seuils de géométrie gelés avant ce lot ; le filtre de repli strict est une **ablation de politique** ajoutée après observation, pas une nouvelle validation indépendante.
- La vérité terrain des générateurs ne pilote ni la sélection de table ni l'orientation du chemin déterministe. Seuls les comparateurs oracles le précisent explicitement. Les modes mesurés sont des prototypes isolés ; la référence linéaire est dérivée des mêmes sources, pas un taux de l'application Windows.
- Les limites de table prédites et attendues sont appariées une à une par recouvrement. Une cellule n'est comptée que si l'ancre (ligne, colonne) et les deux spans sont exacts. Le JSON distingue dimension des lignes, des colonnes et topologie entière, et compte les faux tableaux. Les cellules vides sont comptées comme cellules.
- Les **mots en cellule** et **valeurs numériques en cellule** mesurent des multiensembles exacts dans les cellules appariées, indépendamment de l'ordre des mots. Le dénominateur de rappel est la vérité terrain ; le nombre prédit permet aussi de calculer la précision. Le **texte de cellule exact** compare l'ordre d'écriture après NFC et normalisation des espaces. Le **texte conservé** compte les mots de référence retrouvés dans les cellules ou le repli, pas les insertions. Les valeurs sont comparées avec signe et décimales ; en sortie linéaire, deux nombres contigus peuvent être lus comme un groupement de milliers (ex. `18 519,64`), même si les mots bruts sont présents. Un nombre conservé ne prouve pas sa bonne attribution.
- Plateforme Linux x86‑64, AMD EPYC 9V74, neuf CPU visibles, RAM OS ≈9,7 Gio, PDFium 5.15.2/159.0.8149.0, rendus 200 ppp ; activités concurrentes possibles. Mesures murales et CPU par page, plus `VmHWM` observé du lecteur OCR lors de l'épreuve, pas de pic attribué à l'application entière. CPU cumulé sur les threads peut dépasser le temps mural. Les coûts natifs ne comprennent pas l'ouverture du fichier ni le rendu raster, inutiles dans ce chemin ; les coûts scan incluent rendu, lecture et géométrie. Les prototypes lancent le lecteur par page puis, si nécessaire, en lots de crops ; en application les sessions pourraient être réutilisées. Les distributions p95, avec si peu de pages, sont descriptives.

## Corpus principal : reconstruction de bout en bout

| Approche | Grilles exactes / tables | Texte exact dans la bonne cellule | Mots affectés / attendus | Nombres affectés / attendus |
| --- | ---: | ---: | ---: | ---: |
| Projections linéaires | 0/12 | 0/190 | 0/252 | 0/74 |
| Traits vectoriels PDFium, natif | 4/7 | 45/101 | 68/128 | 19/36 |
| pdfplumber, mode traits, natif | 4/7 | 45/101 | 68/128 | 19/36 |
| Alignement de mots, natif | 4/7 | 72/101 | 88/128 | 26/36 |
| Alignement de lignes OCR stock, scans | 4/5 | 72/89 | 98/124 | 32/38 |
| Traits image + OCR des cellules, scans | 3/5 | 49/89 | 80/124 | 24/38 |
| Hybride stock vectoriel/alignement/raster, natif + scans | **12/12** | **190/190** | **252/252** | **74/74** |
| Hybride adaptatif stock (évite les relectures OCR inutiles) | **12/12** | **190/190** | **252/252** | **74/74** |
| Hybride prudent (abstention si seule preuve d'alignement ou anomalie) | 7/12 | 94/190 | 148/252 | 43/74 |

Le chemin hybride stock a trouvé les 6 fusions exactes ; l'alignement seul aucune. Sur ce lot principal, les 252 mots de table sont présents dans la sortie linéaire mais sans relation garantie. Le chemin avec mots Tesseract n'a pas amélioré le score de l'hybride stock sur ce petit lot. Pas de tableau détecté sur le négatif à deux colonnes.

Pour les cinq scans principaux, coût mural p50/p95 du chemin linéaire **0,85/0,95 s** ; hybride avec rerelecture par cellule **3,69/3,98 s** ; adaptatif **1,26/1,42 s**. CPU p50/p95 respectifs **1,24/1,34**, **10,70/12,01** et **1,73/1,81 s**. Le lecteur stock a atteint environ **235 Mio** sur ce run ; le processus Python principal ≈134 Mio, mesures distinctes et non sommables comme estimation d'un processus Windows. Pas de poids additionnel pour la géométrie ou le chemin hybride stock. Le natif traité sans rendu est d'environ 1 à 2 ms CPU p50 sur ces pages très courtes, après ouverture.

## Lot de résistance : là où la confiance serait dangereuse

| Variante | Grilles exactes / 3 | Faux tableaux / 1 négatif | Cellules exactes / 55 | Mots de cellule conservés, toutes zones / 65 | Nombres dans la bonne cellule / 29 |
| --- | ---: | ---: | ---: | ---: | ---: |
| Linéaire | 0 | 0 | 0 | 47 | 0 |
| Hybride stock / adaptatif | 1 | 1 | 31 | 60 | 17 |
| Hybride avec option mots Tesseract | 1 | 2 | 31 | 57 | 17 |
| Hybride prudent | 0 | 0 | 0 | **60** | 0 |

- **Inclinaison 3° :** LCNet ne fait pas un deskew fin. Le chemin stock ne certifie pas la grille, conserve les 19 mots de référence ; ne pas confondre absence de grille et perte du texte.
- **Règle effacée :** la reconstruction produit des fusions non justifiées (12/20 cellules exactes), signalées par l'écart de relecture. Le repli sans grille conserve la lecture et les extraits supplémentaires en deux variantes explicites, **17/22 mots**, pas 22/22. Cet essai ne peut donc pas promettre un document complet même avec le repli.
- **Table clairsemée multiligne :** 19/20 cellules exactes. Un morceau de cellule est resté dans l'annexe ; ses mots ne sont pas perdus, leur relation est perdue.
- **Formulaire aligné :** alignement et DocLayout proposent à tort une table. Deux méthodes d'accord n'établissent donc pas toujours une preuve indépendante. Le repli prudent rend le formulaire littéral et ne valide aucune grille sur le lot difficile. Son objectif est de rendre l'erreur visible, pas de présenter un meilleur taux de reconstruction.

## Modèles spécialisés et références

| Outil, protocole | Résultat mesuré | Temps / mémoire / poids |
| --- | --- | --- |
| [SLANet+ ONNX](https://huggingface.co/PaddlePaddle/SLANet_plus_onnx/tree/7dbe640e127602bf506815e822c09758de73c482), régions et orientation annotées, 144 ppp | 11/12 topologies exactes à +4 px (194 cellules proposées dont 190 exactes), 12/12 à +12 px ; 6/6 fusions. 3/3 topologies sur le lot difficile **avec zones annotées**. Une fausse ligne de quatre cellules à +4 px sur la continuation du relevé. | p50/p95 ~96/107–109 ms principal, ~102/117 ms résistance ; ≈223–227 Mio RSS ; **7 782 138 octets**, ONNX CPU. |
| [PP-DocLayoutV3 ONNX](https://huggingface.co/PaddlePaddle/PP-DocLayoutV3_onnx/tree/46bbdf188bb0a772c08aed74882ce7e51a8f1ea6), pages entières, orientation annotée, 144 ppp | 12/12 zones trouvées à IoU ≥0,5, aucun faux tableau sur le négatif principal ; 3/3 zones et 1 faux positif sur le lot difficile. Pas de cellules ni de transcription. | p50/p95 1,24/1,42 s principal, 1,26/1,37 s résistance ; ≈1,18 Gio RSS ; **130 502 049 octets**. |
| [SLANeXt wired](https://huggingface.co/PaddlePaddle/SLANeXt_wired_onnx) / [wireless](https://huggingface.co/PaddlePaddle/SLANeXt_wireless_onnx) | Étude documentaire seulement. Deux poids spécialisés, risque de choix incorrect wired/wireless ; comparaison à reporter si SLANet+ plafonne sur des zones candidates réelles. | ONNX, Apache-2.0 indiqué par les fiches ; ordre de grandeur ~368 MB par variante, coût CPU non mesuré ici. |
| [TableFormer v1](https://huggingface.co/docling-project/docling-models/tree/v2.2.0/model_artifacts/tableformer) / [V2 Preview](https://huggingface.co/docling-project/TableFormerV2/tree/main) | Références documentaires distinctes. Pas de benchmark TableFormer ni Docling effectué ici : poids et pipelines non substituables, export/decoder, licence et RSS exacts à qualifier avant intégration. | V1 : dépôt de poids CDLA-Permissive-2.0 ; V2 : fiche Apache-2.0, poids safetensors d'environ 210 MB, pas un remplacement ONNX direct qualifié. |
| [PP-StructureV3](https://www.paddleocr.ai/main/en/version3.x/pipeline_usage/PP-StructureV3.html), résultats historiques | Le [banc précédent](../ocr-benchmark/RESULTATS.md) trouvait 31/36 valeurs bien affectées pour DocLayoutV3 + v6 small + SLANet+ ; le profil fournisseur réduit avait 22/36. Corpus, prétraitement et OCR différents : pas une comparaison appariée avec M6A. | Résultat historique ONNX : 4,46 s p50, 1 485 Mio, 176,1 MB ; non extrapolable au nouveau parcours. |

SLANet+ n'a ni détecté seul les tables ni retrouvé des mots dans ces mesures. DocLayout n'a pas reconstruit les cellules. Le chaînage des deux avec **boîtes prédites**, OCR stock et conservation du texte reste à mesurer. La taille d'une box et sa marge peuvent changer la topologie. Les licences de fiche ne valent pas une décision de redistribution. Aucune dépendance/poids de ce banc n'est livré.

## Précision et restauration

L'adaptateur réutilise le moteur Rust réel de la base avec détecteur déterministe de test (pas une qualification GLiNER). Sur une projection synthétique de cellules contenant deux identifiants fictifs, il a réalisé **2 remplacements**, rétabli **exactement** la projection et confirmé les intervalles byte à byte. Le montant et la référence voisine ne changent pas. Les tests isolés vérifient que l'export structuré s'abstient lorsqu'un remplacement traverse deux cellules. Aucune modification du moteur, de la dernière vérification, des dictionnaires, de DPAPI ou de la restauration de production. Les cas multiformats et la version complète de Windows restent à qualifier.

**Décision :** commencer par transporter la géométrie et les offsets sans toucher au parcours visible. Promouvoir les associations vérifiables en premier, mesurer le secours SLANet+ sur des boîtes non annotées, et ne pas activer un export Markdown qui présente une hypothèse silencieuse comme une table fiable. Voir les [jalons et critères](ARCHITECTURE.md#séquençage-proposé).
