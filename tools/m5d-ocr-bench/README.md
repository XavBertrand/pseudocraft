# M5D.1 · Banc d’essai OCR local

Outil autonome du dépôt, **non intégré à PseudoCraft**. Il compare le moteur
OCRS/RTen du PDFCraft épinglé à Tesseract avec le modèle français. Les cinq PDF
synthétiques générés ont six pages : scan net, faible résolution/JPEG/flou et
inclinaison de 2,4°, scan tourné à 90°, page avec un titre natif et une zone
scannée, document avec une page native et une page scannée. Deux séries de
valeurs entièrement inventées couvrent les accents et des confusions telles
que O/0. Aucun PDF ni modèle n’est livré avec ce banc.

## Reproduire

Depuis ce dossier, avec Rust 1.95, Python/Pillow, la police DejaVu Sans et un
exécutable Tesseract local. Télécharger les trois actifs **avant** l’essai
dans un répertoire dédié, sans les placer dans le dépôt.

| Fichier | Source | SHA-256 |
| --- | --- | --- |
| text-detection.onnx | [OCRS](https://ocrs-models.s3-accelerate.amazonaws.com/text-detection.onnx) | a917b23dbd9524b465df7e922641b3ff2981623df4ded5a0234004ef2fee7cfe |
| text-recognition.onnx | [OCRS](https://ocrs-models.s3-accelerate.amazonaws.com/text-recognition.onnx) | 86c145c2edb96c8caed5b1ebb8f44d706408922211451c309c625157dd6061c5 |
| fra.traineddata | [tessdata_fast 4.1.0](https://raw.githubusercontent.com/tesseract-ocr/tessdata_fast/4.1.0/fra.traineddata) | ced037562e8c80c13122dece28dd477d399af80911a28791a66a63ac1e3445ca |

Les deux actifs OCRS sont ceux de [l’attribution du PDFCraft épinglé](https://github.com/storytold/pdfcraft/blob/a3d4c3c38e909c13173439542df486e1eaa4816e/ATTRIBUTION.toml),
CC BY-SA 4.0 selon cette attribution. Le [jeu de modèles Tesseract](https://github.com/tesseract-ocr/tessdata_fast/tree/4.1.0)
est sous Apache 2.0. Ce banc ne distribue pas ces actifs ni l’exécutable Tesseract.

Linux :

    python3 generate.py --font /usr/share/fonts/truetype/dejavu/DejaVuSans.ttf --out /tmp/ocr-fixtures
    cargo test --release --locked
    RTEN_NUM_THREADS=1 cargo run --release --locked -- /tmp/ocr-fixtures /tmp/ocr-assets /usr/bin/tesseract

Windows (PowerShell, chemins de police et d’exécutable à adapter) :

    python generate.py --font C:\Fonts\DejaVuSans.ttf --out "$env:TEMP\ocr-fixtures"
    cargo test --release --locked
    $env:RTEN_NUM_THREADS = "1"
    cargo run --release --locked -- "$env:TEMP\ocr-fixtures" "$env:TEMP\ocr-assets" "C:\Program Files\Tesseract-OCR\tesseract.exe"

Les commandes Cargo peuvent être passées avec --offline après récupération
des dépendances. L’exécutable du banc lui-même ne télécharge rien. Il valide
les empreintes des modèles et les empreintes des cinq PDF du manifeste
généré. Ne pas utiliser un manifeste ou un binaire Tesseract non fiable.

## Mesure et limites

- PDFCraft rend chaque page à 200 dpi, une par une. Les deux moteurs reçoivent
  les mêmes niveaux de gris en mémoire. Pour Tesseract, image PGM envoyée sur
  stdin et texte reçu sur stdout ; mode --psm 3, modèle fra, un thread
  OpenMP. Pas d’image intermédiaire écrite par le banc.
- Le JSON émis ne contient ni texte reconnu ni chemin local : comptages
  d’erreurs caractères/mots (distance de Levenshtein après normalisation
  des espaces), et verdict exact par champ. La casse, les accents et la
  ponctuation comptent. Un diagnostic supplémentaire pour NIR et IBAN
  ignore l’espacement, uniquement dans la ligne dont le libellé est reconnu.
- Médiane sur trois appels par moteur et par page, sans échauffement séparé.
  Les temps Tesseract comprennent le démarrage du sous-processus ; le
  chargement OCRS est mesuré séparément. Trois sorties doivent être identiques.
- Le comptage des glyphes natifs distingue l’absence de texte des deux
  profils mixtes synthétiques. Le score reste celui de l’**OCR sur le raster
  entier**, y compris le contrôle natif. Il n’y a ni classification produit,
  ni fusion des couches, ni revue, ni export.
- Une page vide ou une lecture non exacte est comptée comme un résultat
  négatif. Aucun feu vert de production ne peut être tiré d’un corpus aussi
  petit. Un vrai profil devra traiter explicitement les rotations et les passages
  incertains, avec un export bloqué tant que leur couverture n’est pas vérifiée.

## Premier résultat (Linux)

[Mesure brute](results-linux.json), en release sous Linux x86-64, CPU AMD
EPYC 9V74, un thread par moteur, Tesseract 5.5.0 / Leptonica 1.84.1,
Pillow 13.0.0 et libjpeg 6.2. SHA-256 de la police de génération :
57f73e11f51999432bf7ab22ce55b6f945d5eca1bf824404cfa9ec2e3718c84e.
Les empreintes des trois modèles sont incluses dans le JSON.

| Ensemble ou contrôle | OCRS (PDFCraft) | Tesseract fra |
| --- | ---: | ---: |
| Erreurs caractères sur les 4 pages scannées/mixte hors rotation (781 caractères) | 91 (11,7 %) | 15 (1,9 %) |
| Champs sensibles lus exactement sur ces mêmes pages (16 occurrences, 8 valeurs distinctes) | 4/16 | 8/16 |
| Noms accentués sur ces mêmes pages | 0/4 | 4/4 |
| IBAN sur ces mêmes pages, même après retrait des espaces | 2/4 | 0/4 |
| Champs exacts sur la page tournée à 90°, sans correction d’orientation | 0/4 | 0/4 |
| Glyphes natifs sur la page mixte intrapage | 18 | 18 |

Les quatre pages comprennent deux rendus identiques du scan net (isolé et
dans le PDF mixte multipage) ; il s’agit d’occurrences, pas de quatre textes
indépendants. Les médianes par page, hors rotation et hors page native,
sont de 0,77 à 2,16 s pour OCRS et de 0,37 à 0,40 s pour Tesseract sur cette
machine. Elles ne préjugent pas des temps ni de la mémoire sur Windows.

**Suite proposée :** Tesseract fra comme référence provisoire pour le texte
français, sans l’activer dans l’application tel quel. Évaluer d’abord la
rotation et une seconde lecture ciblée des identifiants (avec positions et
passages à relire). Une clé de contrôle ne doit pas servir à « deviner »
le numéro reconnu. Qualifier les scans simples et les documents mixtes par
page avant la fusion natif/OCR au sein d’une même page. Vérifier ensuite
Windows MSVC, le paquet hors ligne et la mémoire du processus et de ses
enfants. Aucun de ces points n’est validé par cette mesure.
