# M5D.4 — OCR documentaire expérimental et borné

Cette phase part de `master` **69fa3b9** (fusion de la PR #17). La référence est gelée dans [le benchmark](../../research/ocr-benchmark/MEASURES.md) : **2/10** pièces admises dans l’aperçu, **61/80** champs synthétiques et **0/12** sur les trois quarts de tour sans correction. Les PDF fournis et les poids ne font pas partie de cette branche. L’aperçu **ne donne accès ni à la pseudonymisation OCR ni à l’export**. Les corrections éventuelles de revue ne remplacent ni les données source ni les preuves d’extraction.

## Parcours et invariants

1. **Admission.** Source locale lue par les mêmes contrôles de chemin que l’import, budget d’entrée distinct pour l’aperçu (16 Mio). Le plafond d’import natif et ses contrôles ne sont pas levés. Xref, structures et streams sont bornés ; un format actif/structure non justifiée reste refusé. Voir la suite Rust et le détail de l’admission.
2. **Traitement par page.** Le rendu PDFCraft reçoit des octets déjà validés. Une page à afficher est traitée seule ; on ne garde pas les images de toutes les pages. Un refus par page, un rendu invalide, un dépassement ou un échec OCR sont indiqués, sans fabriquer une transcription. Pouvoir consulter une pièce n’implique pas que toutes ses zones aient été lues.
3. **Voie native.** L’OCR utilise le même recoupement glyphes/positions que l’extraction native, limité au profil préqualifié. Un échec du recoupement ne promeut pas le texte. Les unités géométriques natives sont ramenées à l’aperçu ; la rotation PDF déclarée est appliquée une seule fois.
4. **Voie scan et orientation.** OCRS + PP-OCRv5 Latin reste la pile de lecture. Le petit PP-LCNet propose un quart de tour sur la page déjà rendue, ou sur le raster isolé. Le classement peut s’abstenir. L’utilisateur peut relancer une lecture avec un angle choisi ou retourner au mode automatique. L’original affiché est immuable ; les rectangles de lecture sont ramenés vers son repère par l’inverse du quart de tour. Le crop et la rotation PDF permettent également des rectangles en points de la page originale.
5. **Mixte.** Sur le chemin strict, quand une image unique a une boîte prouvée et qu’elle ne coupe aucune ligne native vérifiée, le pipeline conserve ces lignes et lance l’OCR sur cette image seule. Les occurrences égales situées à deux endroits restent deux occurrences. En cas de chevauchement, de couche non vérifiable ou de géométrie inconnue, pas de fusion annoncée : l’aperçu montre une hypothèse raster accompagnée d’un avertissement. Cette version ne résout pas toutes les couches OCR invisibles.
6. **Structure.** L’aperçu conserve texte normalisé par page, lignes, provenance, géométrie, état de couverture, notifications et offsets UTF‑8 demi-ouverts. Les colonnes à séparation physique nette peuvent être ordonnées séparément ; les alignements répétés à trois colonnes peuvent produire un **tableau candidat**. Il n’invente ni cases vides ni fusions. Les associations difficiles, dispositions synchronisées et tableaux sans indices restent à relire. Aucun mot géométrique n’est déduit artificiellement de la segmentation d’une ligne.
7. **Coût et modes.** Le lecteur ne charge pas DocLayoutV3, SLANet+, UVDoc, Python, un fournisseur réseau d’OCR ou un deuxième runtime. Une page avec texte vérifié n’a pas besoin de reconnaissance. La correction d’angle de la photo reste la même que dans le benchmark. L’extension vers DocLayoutV3 et SLANet+ est conditionnée à la fidélité des cellules sur le holdout et au coût Windows, non à un meilleur CER moyen.

## Poids, installation et intégrité

Les deux poids inchangés et la DLL ORT sont les mêmes que dans le [manifeste de référence](../../research/ocr-benchmark/baseline-assets.tsv). Le classifieur supplémentaire est [PP‑LCNet x1.0 doc ori ONNX](https://huggingface.co/PaddlePaddle/PP-LCNet_x1_0_doc_ori_onnx/tree/7330ab7039123e46af2dc03154b9969aa412c61d), poids Apache-2.0, **6 788 069 octets**, SHA‑256 **af9a0a4f317ff0709ce752067807f819cb15d883f8ecad89f28df1c6ee2d9c92**. Les trois poids font **17 192 061 octets** au total. Le classifieur est téléchargé séparément après disponibilité de la pile de base dans le même cache OCR, vérifié puis publié atomiquement ; un cache ancien hors ligne garde la reconnaissance et la rotation manuelle si le modèle d’angle manque. Aucun document n’atteint le provisionnement. Une installation Internet réussie permet de rejouer hors ligne ; les poids ne sont ni dans Git ni dans Setup/ZIP. Pas de nouvelle DLL ORT ou de dépendance de packaging.

## Procédure Windows (qualification utilisateur)

1. Tester sur Windows 11 x64, 8 Gio, CPU seul. Utiliser un profil de test et **des PDF synthétiques** ; ne pas effacer un cache ou une base en production. Mesurer la mémoire du processus et de WebView2, GLiNER actif, plus la disponibilité globale.
2. Décompresser le ZIP à part, lancer en ligne, vérifier la présence du troisième fichier dans le cache OCR et son SHA-256 via PowerShell `Get-FileHash -Algorithm SHA256`. Couper Internet, relancer et ouvrir plusieurs scans. Tester aussi le mode hors ligne avec seulement les deux anciens modèles : l’aperçu et le tourné manuel doivent rester utilisables.
3. Dans un nouveau dossier, rejouer TXT et PDF natif du corpus existant : revue, export, restauration après redémarrage. Vérifier que l’action « Aperçu OCR » n’est pas une voie de publication. Refaire le test avec Setup, même contenu applicatif.
4. Rejouer les quarts de tour et une page ambiguë, changer d’angle manuellement, vérifier que les surlignages pointent toujours sur la page originale. Rejouer un PDF à la fois natif et scan, une grille et deux colonnes. Une zone absente et une page hors budget doivent être visibles en naviguant. Refaire en séquence une pièce multipage, mesurer froid, chaud, médiane, p95 et pic RAM ; comparer les deux archives sur une machine propre.
5. Rejouer les cas refusés avec un contrôle sûr : fichier incomplet, page hors budget, annotation active, incohérence stream/image. Ces cas doivent être refusés ou explicitement non traités, jamais qualifiés « complets ».

## Roadmap résiduelle

1. Élargir le corpus indépendant annoté et qualifier les profils PDF encore refusés, sans récupération arbitraire des offsets, des références ou des streams.
2. Évaluer une correction fine/UVDoc sur des pages pliées, inclinées et en perspective ; intégrer seulement en cas de meilleur rappel vérifié sans dégrader la localisation.
3. Qualifier colonnes et tables sur de vrais schémas avec documents fictifs : cellules vides, fusions, assignments et dédoublonnage par preuves géométriques. Tester DocLayout/SLANet à la demande avant toute décision de distribution.
4. Avant toute activation d’export, exiger un bilan complet par zone, une revue explicite des zones critiques et une validation indépendante des octets de sortie. Ne jamais réutiliser les pixels originaux sensibles.

## Choix du reconnaisseur : même segmentation, deux modèles

[L’essai apparié](../../research/ocr-benchmark/matched-recognition/README.md) réutilise **159 crops identiques** sur les 12 pages de référence, ORT 1.24.3, un thread CPU. Les adaptations d’entrée propres à chaque poids restent nécessaires. Le v5 produit donne **71/80** champs, le v6 small **76/80**. Ce dernier récupère six occurrences, mais seulement deux références distinctes répétées dans trois tableaux, et perd une référence dégradée. En contrepartie, le CER se dégrade (**0,289 % → 0,578 %**), ainsi que le WER et les accents, et la médiane chaude par crop augmente (**38,1 → 47,1 ms** dans cette VM). C’est un essai du reconnaisseur sur des découpes de référence, pas un score OCR de bout en bout. Le v5 reste donc le lecteur par défaut ; le v6 peut être qualifié plus tard comme seconde lecture dédiée, jamais comme écrasement automatique. OAR-OCR reste un candidat d’expérimentation isolée : la version attestée dans la #17 ne partage pas le même couple `ort`/DLL que PseudoCraft, et aucune seconde DLL n’a été introduite ici.

## Rejouer les métriques natives

Depuis la racine du dépôt, Linux pour la campagne hors réseau (Python est un outil de banc, pas un prérequis du logiciel) :

```bash
PYTHONDONTWRITEBYTECODE=1 python research/ocr-benchmark/generate.py ../ocr-synth
PYTHONDONTWRITEBYTECODE=1 python tools/m5d-documentary/mixed_holdout.py ../ocr-holdout
cargo build --locked --release -p anonym-service --features ocr-preview --example ocr_preview
taskset -c 0 python tools/m5d-documentary/qualify.py synthetic ../ocr-synth ../resultats.json \
  --bin target/release/examples/ocr_preview --models /chemin/cache-ocr --ort /chemin/libonnxruntime.so.1.24.3
```

Rejouer le même script avec `../ocr-holdout`. Le mode privé prend un seul PDF par répertoire `D01`, `D02`, etc. et appelle exclusivement le mode **sans texte** de l’exemple sous seccomp. Le fichier produit ne conserve ni nom original, ni texte, ni image. `--admission-only` s’arrête après les contrôles d’ouverture pour isoler les refus, sans charger l’OCR. Les 10 PDF fournis ne sont pas un oracle exhaustif : ne pas comparer leur nombre de lignes reconnues à un taux de rappel.

## Verdict mesuré

Les chiffres de la nouvelle voie viennent du Rust release sur Linux x86-64, CPU AMD EPYC 9V74, affinité un CPU, RTen/ORT à un thread pour le banc. Trois nouveaux processus par cas synthétique : la durée inclut l’ouverture et le chargement. Les pics RSS échantillonnés ne comprennent ni WebView ni GLiNER. Les pièces réelles sont testées une fois, hors réseau. [Compteurs publiables](https://github.com/XavBertrand/pseudocraft/blob/04a9f180c3d0b7ffab8f77d5c833211015ca47ce/tools/m5d-documentary/results.json).

| Indicateur | Référence PR #17 | Nouvelle voie |
| --- | ---: | ---: |
| Pièces privées admises | 2/10 | **3/10** ; 9/35 pages en aperçu |
| Champs exacts sur 3 quarts de tour | 0/12 | **12/12**, même lecteur |
| Champs exacts, 12 synthétiques | 61/80 | **73/80** ; les 12 gains viennent des pages tournées |
| CER / WER synthétiques | 38,3 % / 45,3 % | **7,24 % / 10,60 %** |
| Mots accentués retrouvés | 100/150 | **147/150** |
| Ordre : paires d’ancres synthétiques | 37/48 | **43/48** ; colonnes synchronisées signalées ambiguës |
| Ordre : holdout à colonnes décalées | 8/9 | **9/9** |
| Cellules correctes (topologie candidate, texte exact) | 31/36 via prototype lourd #17 | **29/36** ; pas de fusion déduite |
| Processus, 36 essais synthétiques, p50 / p95 | non comparable directement | **1,33 s / 1,67 s**, pic **244 Mio** |
| 9 pages privées affichées, p50 / p95 (rendu + OCR + encodage) | non comparable | **3,18 s / 4,74 s**, pic enfant **432 Mio** |

Le holdout sépare trois cas : texte et image sur deux pages (la page native garde sa provenance), texte natif au-dessus d’une image disjointe (les deux occurrences du même marqueur restent présentes), et recouvrement (aucune fusion annoncée). Le rapprochement des cellules est une **aide à la revue**, pas une preuve de bonne grille. Les résultats ne valident pas encore de cellule fusionnée, de cellule vide, ni l’ordre de deux colonnes lorsque leurs lignes sont synchronisées.

### Les huit refus du lot initial, pièce par pièce

| Pièce (ID arbitraire) | Avant | Après / diagnostic |
| --- | --- | --- |
| D02 | InvalidPdf | **Refus maintenu.** Xref classique et objets lisibles par le parseur de diagnostic ; l’écart exact avec le profil de préflight reste à isoler, sans repli permissif. |
| D03 | InvalidPdf | **Refus maintenu.** Xref classique et objets lisibles séparément ; le profil strict ne l’admet toujours pas. |
| D04 | InvalidPdf | **Refus maintenu.** Neuf entrées xref ne pointent pas exactement sur leur en-tête d’objet ; même le lecteur permissif signale une réparation. |
| D06 | UnsupportedProfile | **Refus maintenu.** Catalogue et ressources graphiques mixtes hors profil attesté ; aucune suppression arbitraire pour forcer le rendu. |
| D07 | FileTooLarge | **StructureLimit.** La limite d’entrée n’est plus le blocage ; l’irrégularité scanner de neuf petits flux est corrigible, mais le budget de travail du document reste bloquant. Il n’est pas levé pour faire passer la pièce. |
| D08 | FileTooLarge | **Admis, sept pages en revue.** Nouveau plafond OCR et correction des sept petits flux scanner CRLF, sans changer l’original, la longueur du fichier ni les offsets xref. |
| D09 | InvalidPdf | **Refus maintenu.** Au startxref déclaré, ni en-tête de table ni en-tête d’objet reconnu ; pas de recherche arbitraire d’un autre offset. |
| D10 | UnsupportedProfile | **Refus maintenu.** Pièce composite dont les flux image utilisent des encodages différents (JPEG et CCITT) ; ce profil n’est pas qualifié dans son ensemble. |

D01 et D05 restent admis. Toute page OCR produite reste à vérifier. Les comptes de pages ne mesurent ni les omissions d’éléments personnels dans ces PDF ni la sécurité d’un export.

### Validation de livraison et contrôle Actions

- **Linux** : 84 tests du service Rust passés en exécution sérialisée, 9 tests ignorés par défaut ; le test LCNet réel à poids vérifiés a ensuite passé séparément sur les 12 PDF synthétiques. Le premier passage parallèle a rencontré un Store(Busy) sur un test de stockage inchangé ; il passe en série. Clippy Rust 1.95 avec --all-targets -- -D warnings passe pour le service OCR.
- **Frontend** : 44 tests et build Vite passés. La correction textuelle est locale au composant d’aperçu, non persistée et non exportée.
- **Erreur CI ciblée** : mixed renvoie un RasterAdmission nommé, sans désactiver clippy::type_complexity. La PR #16 de refonte n’est pas une dépendance de cette branche.
- **Windows natif** : l’exécution du ZIP/Setup sous Windows 11 avec 8 Gio et GLiNER actif n’a pas été effectuée dans cette VM. Vérifier la CI et les artéfacts séparément. Aucun changement de format ni de logique de création du ZIP/Setup.
- [UVDoc à part](../../research/ocr-benchmark/uvdoc-probe/README.md) : sur trois exemples, pas de gain de champs par rapport à l’affine, et sur la page à 4° environ 675 ms contre 63 ms pour le redressement. Les coordonnées inverses de la déformation ne sont pas qualifiées. Ce modèle reste hors produit.

## Mise à jour après la fusion M6

La branche a intégré master b511cc6, qui contient la refonte #16. Les deux conflits ont été résolus en gardant la navigation de M6 et les commandes de lecture et de rotation de la #18. Le test d’intégration ajouté vérifie qu’ouvrir puis fermer l’aperçu laisse intacts l’historique et le brouillon de restauration, sans déclencher d’export. Build frontend et **46 tests** réussis ; service Rust **85 tests** réussis en série et Clippy strict réussi.

Le scanner D07 à neuf pages, auparavant refusé globalement par le budget de travail, ouvre maintenant en **revue partielle : huit pages affichées, neuvième signalée non traitée**. Sur les huit pages affichées, la page 4 donne une transcription vide, signalée comme telle. Le plafond de 128 Mio n’a pas changé. Toutes les pages, même celles qui ne seront pas rendues, passent d’abord le profil strict. Les pages hors budget gardent leur numéro, mais sont neutralisées dans la copie mémoire remise au moteur de rendu (contenu et ressources vides). L’original ne change pas et le parcours de pseudonymisation ne peut pas exploiter ce résultat. Après rejeu du lot privé hors réseau : **3 pièces ouvrent en entier et 1 partiellement**, soit **17 pages avec aperçu sur 35**. Les six autres pièces restent refusées. Ces comptes signalent la disponibilité d’un aperçu, pas l’exhaustivité de sa transcription.

Le test de quota prépare sept pages JPEG : cinq utilisables et deux neutralisées, sans relever le plafond et sans perte de numérotation. Une action interdite ajoutée à la dernière page force toujours le refus de tout le document. Le test synthétique et le rejeu privé ne remplacent pas un essai du portable sur le poste Windows cible.
