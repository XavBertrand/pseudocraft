# M6C.4 : qualification Windows du diagnostic PDFium

Mesure sur le commit `dd82063` avec [Windows expérimental 2022](https://github.com/XavBertrand/pseudocraft/actions/runs/47556130250) et la [qualification LPAC 2022/2025](https://github.com/XavBertrand/pseudocraft/actions/runs/47556130232). Les deux workflows sont verts. Le test du vrai protocole du worker reste distinct du test de qualité documentaire. Le corpus comprend 20 fichiers synthétiques, 22 pages, 21 tableaux annotés et deux pages natives sans tableau. Aucun OCR ni export de production n’est exécuté. Le chemin PDFCraft de référence et le diagnostic PDFium ont été mesurés dans le même workflow.

| Indicateur | PDFCraft natif strict (référence Windows) | Diagnostic PDFium LPAC |
| --- | ---: | ---: |
| PDF admis ou examinés avec succès, selon le chemin | 0/20 | 20/20 |
| Pages atteignant l’analyse du chemin mesuré | 0/22 | 22/22 |
| Topologies exactes parmi les tableaux de référence | 0/21 sorties exactes (aucune sortie) | 5/21 (23,8 %) |
| Fragments annotés retrouvés, en cellule ou en texte libre | 0/299 en sortie (aucune sortie) | 157/299 (52,5 %) |
| Valeurs annotées retrouvées dans la bonne cellule | 0/113 en sortie (aucune sortie) | 19/113 (16,8 %) |
| Cellules exactes (bonne ancre, bon contenu/état) | Aucune grille à noter | 50/317 |
| Non-reconstruction : tableau de référence sans émission correspondante | Non applicable : 20 refus en amont | 15/21 (71,4 %) |
| Grilles émises : exactes / émises | Non applicable | 5/6 |

Un document examiné n’est pas nécessairement transcrit. Un refus PDFCraft n’est pas une abstention du solveur. Pour PDFium, la non-reconstruction de 15 tableaux comprend huit tableaux scannés, sans OCR à ce jalon. Sur les **13 tableaux des pages natives ou mixtes**, sept n’ont pas de grille émise (53,8 %), cinq ont une grille exacte et un a une grille dont les axes ne respectent pas la structure de référence. Sur les pages natives seules : six abstentions pour douze tableaux (50 %). Les deux pages négatives restent sans grille. Les 22 pages ont été scorées, y compris les pages scannées signalées sans transcription.

| Type de page (vérité terrain) | Pages | Grilles exactes / attendues | Fragments retrouvés / attendus | Nombres à la bonne cellule / attendus | Sans grille correspondante |
| --- | ---: | ---: | ---: | ---: | ---: |
| Native | 13 | 5/12 | 146/157 | 19/53 | 6/12 |
| Mixte dans une page | 1 | 0/1 | 11/11 | 0/3 | 1/1 |
| Scannée | 8 | 0/8 | 0/131 | 0/57 | 8/8 |
| **Tout le corpus** | **22** | **5/21** | **157/299** | **19/113** | **15/21** |

La page mixte conserve les 11 fragments **natifs du tableau**, pas le texte de l’annexe raster. Le formulaire vectoriel imbriqué, classé indéterminé, ne restitue aucun des 11 fragments attendus de sa grille. Le document recadré et la page native du document hybride fournissent chacun une grille exacte avec les trois nombres à leur place. Les tableaux sans bordures, les fusions et les traits insuffisants retombent en texte libre sur ce lot.

## Risque identifié : orientation logique à 90°

Le cas avec un `/Rotate 90` conserve ses 11 fragments mais émet une grille dans le repère affiché plutôt que dans les axes de lecture du tableau d’origine. Les trois valeurs de ce cas ne correspondent pas aux cellules logiques de référence. En dehors de ce cas, les cinq grilles émises sont exactes et les 19 valeurs numériques qu’elles contiennent sont bien affectées. Aucun tableau émis n’est sans correspondant géométrique : la mauvaise orientation est un échec **au sein** d’un vrai tableau, pas un faux tableau. Ne pas traiter la réussite des tests CropBox/rotation du protocole comme une preuve de restitution logique. Avant toute promotion au pipeline ou à l’export, il convient de qualifier une remise dans le repère de lecture, ou de s’abstenir si ce repère n’est pas prouvé.

## Précision et performances

Le test exhaustif du worker vérifie que les **100 001** valeurs de l’ancienne représentation décimale et de la nouvelle grille entière se décodent à l’identique. Aucune quantification n’est ajoutée par le format IPC. Le demi-pas de la grille vaut au plus **0,02048 pt** sur un axe de 4096 pt, soit environ **0,00723 mm** (environ **0,00149 mm** sur la hauteur A4). Cette borne ne qualifie ni les transformations internes de PDFium ni la justesse des boîtes de glyphes.

Diagnostic par document, mesure Windows 2022, 20 exécutions : **243 ms médiane**, **404 ms p95** (rang le plus proche) et **6,99 Mio** de pic du working set du processus CLI hôte. Ce pic exclut les enfants LPAC et ne mesure pas toute l’application. Les temps proviennent du diagnostic sans scoreur, ce dernier étant invoqué séparément. La référence refuse avant reconstruction, donc une comparaison des latences des deux parcours complets n’est pas interprétable.

**Verdict.** Le diagnostic local est utilisable pour les essais WSL, mais la fidélité des associations n’est pas suffisante pour activer un export structuré. La PR reste en brouillon. Les essais utilisateur sur PDF réels, la restitution logique des pages tournées et la qualification raster sont distincts et ne sont pas déclarés validés. Aucun contenu privé, Markdown non pseudonymisé ni binaire n’est publié.
