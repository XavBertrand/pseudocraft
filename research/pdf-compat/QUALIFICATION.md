# Qualification PDFium → LCNet → OCR, décembre 2026

**Verdict : ne pas activer la pseudonymisation ni l'export Markdown.** PDFium ouvre 10/10 PDF, rend et envoie 35/35 pages à LCNet puis à OCRS + PP-OCRv5 Latin. Une hypothèse non vide revient à chaque page, mais 31/35 signalent un ordre ou un regroupement ambigu, 28/35 des zones détectées mais illisibles. Deux tableaux candidats seulement sont repérés et aucun n'est certifié. Aucun PDF ni contenu privé n'est publié.

## Corpus privé, Linux x64

Baseline #18 : 17/35 pages affichées (quatre fichiers admis dont un partiellement), dont une transcription vide. La chaîne de comparaison à 200 ppp applique l'OCR à toutes les pages. **0 page traitée en natif uniquement et 0 par fusion** dans cette mesure. Les indices natif/image proviennent de l'audit PDFium : ils ne prouvent ni un texte visible ni une véritable page mixte.

| PDF | Identifiées/rendues/OCR | Natif/image (indices) | Ambiguës | Illisibles (zones) | Pages tournées | Durée (s) | Pic (Mio) |
|---|---:|---:|---:|---:|---|---:|---:|
| D01 | 1/1/1 | 0/1 | 1 | 1 | — | 4,27 | 224,0 |
| D02 | 1/1/1 | 0/1 | 1 | 1 | 1 | 2,15 | 236,3 |
| D03 | 1/1/1 | 0/1 | 1 | 1 | — | 2,57 | 244,0 |
| D04 | 2/2/2 | 0/2 | 2 | 2 | — | 3,65 | 238,9 |
| D05 | 1/1/1 | 0/1 | 1 | 1 | — | 2,34 | 220,9 |
| D06 | 4/4/4 | 4/1 | 2 | 3 | — | 10,74 | 239,4 |
| D07 | 9/9/9 | 0/9 | 8 | 6 | 1, 2, 8, 9 | 22,02 | 224,7 |
| D08 | 7/7/7 | 0/7 | 6 | 6 | 1, 2, 6, 7 | 18,60 | 226,1 |
| D09 | 7/7/7 | 7/7 | 7 | 5 | — | 23,57 | 238,8 |
| D10 | 2/2/2 | 2/2 | 2 | 2 | — | 9,44 | 239,7 |

Pipeline séquentiel isolé, rechargement du modèle par page, 1 thread ORT intra/inter et Rayon, AMD EPYC 9V74, 9 CPU logiques accessibles, 9,7 Gio de RAM visibles. PDFium 159.0.8149.0, ORT 1.24.3. Les temps (p50 **2,72 s**, p95 **4,38 s**) incluent rendu, transport et OCR à froid ; p95 par rang supérieur. Le maximum RSS est un échantillonnage à 15 ms des arbres enfants, pas le pic Tauri/WebView2/GLiNER. Les tours privés sont des décisions du modèle : aucune vérité visuelle de rotation ne les certifie. Une autre page reste signalée incertaine.

## Comparaison indépendante, pas un rappel OCR

Sur 13 pages, glyphes visibles MuPDF et repères géométriques. Sur les 22 autres, ancres de Tesseract FR/EN à confiance ≥ 80. Exclusion des glyphes cachés ou transparents. Les ancres exactes sont sensibles à la casse et aux caractères accentués ; une correspondance est cherchée dans la zone, pas simplement ailleurs. L'échantillon ne certifie pas la couverture et ne recense pas systématiquement les noms, adresses ou mentions manuscrites.

| Source de repère | Catégorie | Exact dans la zone | Zone OCR intersectante |
|---|---|---:|---:|
| MuPDF visible | Mots accentués | 280/381 | 380/381 |
| MuPDF visible | Autres mots retenus | 1342/1736 | 1731/1736 |
| MuPDF visible | Montants | 18/35 | 35/35 |
| MuPDF visible | Dates | 90/129 | 129/129 |
| MuPDF visible | Références | 3/13 | 13/13 |
| Tesseract | Mots accentués | 291/336 | 336/336 |
| Tesseract | Autres mots retenus | 1236/1454 | 1453/1454 |

De nombreuses divergences ont une boîte OCR proche : reconnaissance, réunification de plusieurs segments et normalisation des valeurs sont des pistes distinctes de la détection. Les cas « texte exact ailleurs » ne prouvent pas que la bonne occurrence a été retenue. Un mot répété n'est pas nécessairement un doublon. Impossible de classer chaque divergence sans annotation visuelle indépendante, ni de certifier la qualité des tableaux privés. Les formes dynamiques et annotations ne sont pas initialisées par le worker.

## Résolutions, tableaux et ordre : vérité synthétique

Même corpus de 12 pages de la PR #17 et mêmes 80 champs. CER/WER normalisés NFC et espaces : les inversions d'ordre comptent, les accents et la ponctuation sont préservés.

| Résolution | Champs | CER | WER | Cellules exactes | Paires dans l'ordre (attendues) | Rotations | Médiane/page |
|---|---:|---:|---:|---:|---:|---:|---:|
| 150 ppp | 73/80 | 287/3952 | 63/585 | 20/36 | 151/183 | 12/12 | 0,87 s |
| 200 ppp | 73/80 | 286/3952 | 62/585 | 29/36 | 149/183 | 12/12 | 0,93 s |

Gardons 200 ppp pour les tableaux, sans relire systématiquement. Les deux pièces à deux colonnes donnent 16/16 champs mais seulement 51/66 paires ordonnées chacune : résolution et qualité des mots ne suffisent pas. L'heuristique à 200 ppp ne modélise pas les fusions.

Le prototype PP-StructureV3 / SLANet+ / PP-OCRv6 small sur les mêmes images PDFium à 200 ppp retrouve la topologie des tableaux à bordures et de la cellule fusionnée, 11/12 valeurs bien associées dans chacun. Il rate le tableau sans bordures (0/12 ; 9/12 avec le candidat actuel) et perd la moitié des champs sur les deux pièces multicolonnes (8/16). La seconde passe s'étend de 12,7 à 19,6 s/page sur les cinq fixtures : jamais en chemin par défaut, et pas de remplacement OCR sur cette seule preuve. Cet essai utilise PP-DocLayout_plus-L du pipeline éditeur, **pas** DocLayoutV3. Pour ce dernier, voir le [banc ONNX distinct](../ocr-benchmark/alt_structure.json).

## Intégration et conditions avant activation

- **Fusion expérimentale** : exactitude textuelle + fort chevauchement requis pour réunir deux hypothèses ; les mentions répétées à des positions différentes restent séparées. Toute divergence visible et toute zone explicitement manquante portent un avertissement. Une couche invisible/non vérifiée n'écrase aucun texte OCR. Le prototype n'est pas relié à un inventaire de glyphes certifié du worker sur le corpus privé.
- **Manuscrit** : revue locale et réversible, jamais détecté ou supprimé automatiquement. `[ZONE MANUSCRITE NON TRANSCRITE]` remplace seulement l'affichage d'une ligne que l'utilisateur marque. Le signalement sans boîte conserve tout l'imprimé et demande une vérification de la page. Ni persistance ni export.
- **Windows** : [kit synthétique et procédure](windows-sandbox/README.md). Le worker refuse tout PDF qui n'appartient pas à la courte liste de fixtures synthétiques épinglées ; aucune activation du chemin PDFium pour les documents utilisateur, aucun PDFium dans le Setup ou ZIP de l'application. La compilation croisée ne valide ni LPAC/Job en fonctionnement, ni l'absence d'accès au périmètre des dossiers par un canari DPAPI, ni le budget WebView2 + GLiNER. Lancer le test sur Windows 11 standard et hors ligne. Ne jamais modifier les exemptions ou pare-feu pour le faire passer.

Reproduire sous Linux avec `qualify.py --help` après compilation de l'exemple avec `cargo build -p anonym-service --features pdf-compat-research --release --example pdf_compat_ocr --locked`. Le script n'écrit que des mesures. Une annotation optionnelle `DNN/pN.json`, locale et jamais publiée, fournit `provenance: "visual_annotation"`, ancres (texte, catégorie, boîte normalisée optionnelle) et paires d'indices `order`. `qualify_synthetic.py` reproduit le test apparié. Python est utilisé en recherche et préparation CI, pas par le worker ou le kit.
