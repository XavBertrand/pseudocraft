# M5D · Aperçu OCR local (expérimental)

Dans un dossier ouvert, cliquer sur **Aperçu OCR d’un PDF scanné ou mixte
(expérimental)**. La page rendue par PDFCraft est affichée à côté des lignes
lues par PaddleOCR Mobile Latin. Cliquer sur une ligne pour voir son
emplacement. Les mots ne sont ni corrigés par dictionnaire ni validés par
une clé bancaire.

Ce parcours ne lance pas GLiNER, n'enregistre aucun résultat et ne crée
aucun brouillon ni export. Une page sans lignes détectées n'est jamais
présentée comme une page vide. Les PDF textuels suivent toujours le chemin
d'import existant. Les PDF mixtes répondant au profil peuvent être affichés
page par page; l'aperçu ne fusionne pas au niveau du texte les couches
native et OCR. Le moteur OCR utilise le modèle de localisation OCRS,
puis PaddleOCR pour lire les recadrages des lignes, sans Tesseract ni Python
dans l'application. Les moteurs et les PDF restent locaux.

## Installation automatique et utilisation hors ligne

Au démarrage, le portable et Setup vérifient les caches GLiNER et OCR en
arrière-plan, avant l’ouverture d’un dossier. Les deux modèles OCR
(environ 10 Mo au total) sont téléchargés automatiquement au besoin dans
`~/.pseudocraft/models/ocr`, à côté de `~/.pseudocraft/models/gliner`.
Les fichiers sont vérifiés par taille et SHA-256 avant remplacement.
Les lancements suivants réutilisent les fichiers valides hors ligne.
En cas d’échec, **Réessayer le chargement** relance la préparation qui a
échoué. Les modèles vérifiés d’un ancien `assets/ocr` peuvent combler un
cache manquant ou endommagé. Le ZIP et Setup distribuent le moteur, et le
cache contient les poids. Les moteurs sont chargés à la première analyse
ou au premier aperçu, après vérification de leurs ressources.

Sources et empreintes des modèles :

| Fichier | Source | SHA-256 |
| --- | --- | --- |
| `text-detection.onnx` | [OCRS](https://ocrs-models.s3-accelerate.amazonaws.com/text-detection.onnx) | `a917b23dbd9524b465df7e922641b3ff2981623df4ded5a0234004ef2fee7cfe` |
| `latin_PP-OCRv5_rec_mobile.onnx` | [PaddleOCR exporté par RapidOCR](https://www.modelscope.cn/models/RapidAI/RapidOCR/resolve/v3.10.0/onnx/PP-OCRv5/rec/latin_PP-OCRv5_rec_mobile.onnx) | `b20bd37c168a570f583afbc8cd7925603890efbcdc000a59e22c269d160b5f5a` |

Le détecteur OCRS est attribué dans
[PDFCraft](https://github.com/storytold/pdfcraft/blob/a3d4c3c38e909c13173439542df486e1eaa4816e/ATTRIBUTION.toml)
(CC BY-SA 4.0). Voir aussi [l'attribution RapidOCR](https://github.com/RapidAI/RapidOCR/blob/14d12ff9cc7f7c8354871e49811bd9fbde4860b0/python/MODEL_LICENSES.md).

## Limites du premier profil

- PDF local d'au plus 1 Mio/32 pages. Rendu à 200 dpi, une page en
  mémoire à la fois, dimensions vérifiées avant le rendu.
- Le profil scan vérifie l’image JPEG 8 bits et son placement. Il corrige
  en mémoire un écart de longueur lié aux fins de ligne dans le flux
  d’affichage de certains scanners.
- Le profil mixte vérifie la structure, les images JPEG ou Flate et leurs
  limites de décodage. Il admet les groupes de transparence DeviceRGB
  bornés et écarte les liens sans bordure du rendu. Les formulaires, les
  annotations avec apparence, les actions actives et les autres compositions
  restent hors profil.
- Pas de correction automatique de l'orientation du scan dans cet aperçu.
- Une fois le profil et les performances de l'exécutable Windows vérifiés,
  la suite est une revue de transcription complète et une vérification de
  la couverture des zones, avant d'autoriser un export pseudonymisé.

Pour les essais natifs sur **documents synthétiques seulement** :

    cargo run -p anonym-service --locked --features ocr-preview \
      --example ocr_preview -- <dossier-des-modèles> <runtime-épinglé> <PDF-synthétique>

Le banc de tests de localisation par libellé est documenté séparément dans
`tools/m5d-ocr-bench`. Le résultat de ce banc ne qualifie pas la lecture
complète de pages juridiques.

### Vérifié sur Linux

Compiler l'exemple natif en release, générer les cinq PDF synthétiques avec
`generate.py --preview-profile`, puis lire chaque page sur un thread OCR.
Les 6 pages ont donné un aperçu, dont la page mixte intrapage et le document
natif + scan. Quatorze des vingt occurrences sensibles sont présentes à
l'identique dans la transcription (espaces ignorés pour IBAN et NIR),
dont 2/5 IBAN. Les deux PDF contenant l'IBAN alphanumérique gardent une
confusion O/0. Aucun des quatre champs du scan tourné à 90° n'est exact.
Les essais ne qualifient ni un export ni le paquet Windows.
