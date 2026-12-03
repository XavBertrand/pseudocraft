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

## M5D.2 · Orientation et relecture ciblée (option expérimentale)

Le mode initial ne change pas. Pour ajouter la comparaison ciblée, télécharger
[fra.traineddata de tessdata_best 4.1.0](https://raw.githubusercontent.com/tesseract-ocr/tessdata_best/4.1.0/fra.traineddata)
dans un répertoire **distinct** des actifs fast. Son SHA-256 est
907743d98915c91a3906dfbf6e48b97598346698fe53aaa797e1a064ffcac913.
Sur le même corpus :

    RTEN_NUM_THREADS=1 cargo run --release --locked --offline -- \
      /tmp/ocr-fixtures /tmp/ocr-assets /usr/bin/tesseract --targeted /tmp/ocr-assets/best

Ce mode garde le score initial et lui ajoute une expérience sans modifier les PDF :

1. Sur les scans sans texte natif, essayer les quatre quarts de tour. Le score
   utilise le nombre de libellés attendus **comme types de champs** lus sur
   des lignes allant visuellement de gauche à droite, ainsi que la confiance
   médiane des mots de ces lignes. Le TSV de Tesseract fournit leur géométrie. Il ne consulte pas les valeurs de référence.
   Avec moins de deux libellés ou un écart trop faible, le résultat demande
   une revue au lieu de choisir une orientation. Cette heuristique cible ce
   corpus de formulaires ; elle ne détecte pas encore l’orientation d’un
   récit sans libellé, d’une page de signatures ou d’un document manuscrit.
2. Sur le scan orienté, comparer la concentration des lignes de pixels sombres
   entre −4° et +4°, par pas de 0,5°. N’appliquer le redressement qu’en cas
   d’amélioration suffisante, et conserver le scan orienté initial si les
   indices OCR se dégradent nettement. Une page avec texte natif n’est jamais
   tournée en entier dans ce banc ; tourner une zone scannée isolée reste
   à implémenter.
3. Détecter des libellés explicites par TSV, recadrer la valeur adjacente
   en mémoire, et relire le recadrage avec fast et best en mode ligne unique.
   Signaler les libellés manquants ou ambigus et les divergences. Même trois
   lectures identiques ne valident pas la valeur. Le rapport permet de
   compter les accords erronés à l’aide de l’oracle synthétique.

Les champs IBAN et NIR sont comparés ignorant seulement les blancs ; il n’y
a ni correction de caractère ni reconstruction par clé de contrôle. Les
valeurs, textes OCR et recadrages ne sont pas inclus dans le rapport. Le temps
du mode ciblé est une mesure unique par page (sous-processus inclus), pas une
médiane comparable directement à la première passe. Aucun changement dans
l’application, aucun essai portable Windows ni essai sur données réelles.

### Résultat de la relecture ciblée (Linux)

[Mesure brute](results-targeted-linux.json), même corpus à 200 dpi, CPU AMD
EPYC 9V74, un thread par moteur, Tesseract 5.5.0. Les vingt occurrences
comprennent des répétitions de valeurs et ne représentent pas vingt cas
indépendants. Les champs du contrôle purement natif ne sont pas inclus.

| Lecture | Champs exacts sur 20 | IBAN exacts sur 5 |
| --- | ---: | ---: |
| Page entière, sans redressement | 8 | 0 |
| Page entière, après orientation et redressement | 10 | 0 |
| Recadrage ligne unique, modèle fast | 11 | 0 |
| Même recadrage, modèle best | 12 | 0 |

Le scan tourné reçoit la correction attendue de 90° et passe de 0 à 2 champs
exacts sur 4 à la lecture pleine page. Le scan dégradé est redressé de 2,5°
en valeur absolue. La page mixte intrapage reste intacte ; ses lignes
sensibles sont tout de même recadrées lorsque les libellés sont reconnus.

Sur 20 champs, les trois lectures divergent 8 fois. Sur les 12 accords,
seuls 7 sont exacts : **les cinq IBAN sont unanimement mal lus**, même sans
compter les espaces. Ne pas traiter l’accord des moteurs comme une preuve.
La passe ciblée coûte 1,30 à 3,09 s par page contenant des champs sur cette
machine, orientation incluse. Le scan net est présent deux fois.

Prochaine mesure conseillée : ajouter des zones bancaires plus variées,
comparer le rendu à 200 et 300 dpi quand le scan contient assez de détail,
puis tester une lecture réellement indépendante (p. ex. OCRS sur le même
recadrage). La fusion intra-page, la revue visuelle et la qualification
Windows restent hors périmètre.

## M5D.3 · Reconnaissance indépendante avec PaddleOCR

Option du banc uniquement. Il s’agit du **lecteur de ligne** PP-OCRv5 mobile
Latin, pas du pipeline PaddleOCR complet. Tesseract repère les champs ;
le même recadrage gris part vers Tesseract et PaddleOCR, sans écritures
intermédiaires, et sans détection de page supplémentaire par PaddleOCR.

- [Modèle Latin et langues](https://www.paddleocr.ai/main/en/version3.x/algorithm/PP-OCRv5/PP-OCRv5_multi_languages.html).
- [Export ONNX épinglé par RapidOCR](https://github.com/RapidAI/RapidOCR/blob/14d12ff9cc7f7c8354871e49811bd9fbde4860b0/python/rapidocr/default_models.yaml)
  et [attribution de l’export](https://github.com/RapidAI/RapidOCR/blob/14d12ff9cc7f7c8354871e49811bd9fbde4860b0/python/MODEL_LICENSES.md).
- [Télécharger latin_PP-OCRv5_rec_mobile.onnx](https://www.modelscope.cn/models/RapidAI/RapidOCR/resolve/v3.10.0/onnx/PP-OCRv5/rec/latin_PP-OCRv5_rec_mobile.onnx)
  dans les actifs locaux. Empreinte vérifiée au chargement :
  b20bd37c168a570f583afbc8cd7925603890efbcdc000a59e22c269d160b5f5a.

Exemple Linux, après avoir constitué les actifs des deux étapes précédentes
et créé un environnement Python isolé :

    python3 -m venv /tmp/ocr-paddle-venv
    /tmp/ocr-paddle-venv/bin/python -m pip install -r requirements-paddle.txt
    /tmp/ocr-paddle-venv/bin/python -m unittest -q test_paddle_worker
    RTEN_NUM_THREADS=1 cargo run --release --locked --offline -- \
      /tmp/ocr-fixtures /tmp/ocr-assets /usr/bin/tesseract --targeted /tmp/ocr-assets/best \
      --paddle /tmp/ocr-paddle-venv/bin/python /tmp/ocr-assets/latin_PP-OCRv5_rec_mobile.onnx

Le chargement est effectué une seule fois dans un processus Python local,
avec ONNX Runtime CPU sur un thread. Chaque recadrage est redimensionné
proportionnellement à 48 pixels de haut, normalisé et complété à droite
si nécessaire. Le décodage CTC lit l’alphabet inclus dans le modèle.
Il n’y a ni dictionnaire de correction ni validation par clé de contrôle.
Les cas non localisés restent des échecs de couverture, même si le
reconnaisseur est performant sur un recadrage connu.

Le JSON ajoute le temps de démarrage (imports et chargement), le temps
de calcul de PaddleOCR et le temps aller-retour pour chaque champ. Une
exécution par recadrage, sans échauffement séparé. Il contient des verdicts
booléens, pas le texte OCR. Le coût affiché par champ n’inclut pas les passes
Tesseract nécessaires pour orienter la page ou localiser les champs.

### Premier résultat PaddleOCR (Linux)

[Mesure brute](results-paddle-linux.json), AMD EPYC 9V74, un thread CPU,
ONNX Runtime 1.23.2. Même corpus et mêmes recadrages que M5D.2 (20 occurrences,
avec répétitions, dont deux valeurs d’IBAN distinctes).

| Lecture du même recadrage | Champs exacts sur 20 | IBAN exacts sur 5 |
| --- | ---: | ---: |
| Tesseract fra fast | 11 | 0 |
| Tesseract fra best | 12 | 0 |
| PP-OCRv5 mobile Latin | 18 | 3 |

PaddleOCR contredit les cinq accords erronés de Tesseract sur les IBAN et
donne la bonne valeur dans trois cas. Les deux autres résultats sont encore
faux : les deux occurrences correspondent au même IBAN synthétique
alphanumérique, sur le scan dégradé et sur la page mixte intrapage. Une
divergence doit déclencher une revue à partir de l’image, pas une sélection
automatique du résultat PaddleOCR.

Le temps médian aller-retour du lecteur PaddleOCR est de 35,2 ms par champ
(au plus 88,7 ms sur ce corpus), avec un démarrage mesuré à 172 ms, hors
détection des champs. Ce sont des mesures Linux de ce banc, pas un budget
Windows avec GLiNER chargé. Il reste à élargir le corpus bancaire, vérifier
les cas où Tesseract ne localise pas le champ, et mesurer mémoire et temps
dans le portable avant toute activation dans PseudoCraft.

## M5D.4 · Corpus bancaire indépendant

[Mesures Linux](results-bank-holdout-linux.json). 48 chaînes différentes au
format IBAN français, toutes impropres au paiement (clé 00), dont 24
alphanumériques. 24 chaînes passent délibérément le seul test arithmétique
MOD 97 malgré la clé interdite. Trois polices, plusieurs libellés, scans
basse résolution, JPEG flou, contraste faible, inclinaison de 3°, et huit
champs sans libellé. Ce test indépendant travaille sur des images de
formulaires, pas sur le chemin d’import PDF de l’application. Aucun
rendu PDF ni correction d’orientation ne fait partie de cette mesure.

    python bank_holdout.py --model /tmp/ocr-assets/latin_PP-OCRv5_rec_mobile.onnx \
      --fonts /usr/share/fonts/truetype/dejavu --fast /tmp/ocr-assets \
      --best /tmp/ocr-assets/best --tesseract /usr/bin/tesseract

PaddleOCR : 34/48 lectures exactes bout en bout, 34/40 parmi les champs
repérés par Tesseract. Sans libellé, aucune localisation, mais Paddle
lit 7/8 si on lui donne le recadrage de référence. Sur les mêmes 40
recadrages détectés, Tesseract best en lit 1, et il existe un accord
erroné. PaddleOCR met environ 52 ms par champ repéré sur le CPU Linux
du banc, repérage exclu. Ne pas traiter une forme, une clé ou l’accord
des deux moteurs comme preuve de couverture.

Ce banc mesure une relecture ciblée par libellé. Le premier aperçu
expérimental de l’application cherche des lignes sur l’image entière,
sans dépendre de ces libellés. Ce ne sont pas les mêmes pipelines.
