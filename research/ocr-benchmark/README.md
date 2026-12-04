# Benchmark OCR local pour PseudoCraft

**Périmètre :** étude hors application. Aucun changement de code produit, de dépendances, de CI ou de packaging. Le corpus fourni n'est ni inclus ni requis pour reproduire le corpus synthétique.

- [Résultats et décision](RESULTATS.md) : comparaison expérimentale, performances, limites et choix.
- [Audit de PseudoCraft et PDFCraft](AUDIT.md) : versions effectives, chemin natif et chemin OCR, architecture cible et roadmap.
- [Catalogue des modèles et licences](MODELES.md) : références, poids et compatibilité, dont OAR-OCR.
- [Rejouer les comparaisons](#reproduction) : outils indépendants, configurations et protocole.

## Protocole et garde-fous

- Les dix pièces sont toutes lisibles comme PDF malgré une pièce sans MIME PDF. L'unité de mesure est la page ; les identifiants de documents sont arbitraires. Ni fichiers, ni noms d'origine, ni extraits, ni empreintes des pièces privées ne figurent ici. Les résumés privés ne gardent que des compteurs.
- Les PDF synthétiques ont une vérité terrain indépendante construite lors du dessin : texte, ordre attendu, chaînes cibles et relations de ligne. 12 cas unipages couvrent rotations 90/180/270°, inclinaison de 4°, bruit/flou, tableau avec/sans bordures, ligne fusionnée, colonnes FR/EN, et texte natif au-dessus d'un scan sur la même page. Ils sont volontairement petits, pas représentatifs de tous les modèles de pièces. Peu de polices ; aucune mesure fiable sur l'écriture manuscrite ou des tableaux multipages.
- Tous les moteurs de référence sont exécutés avec 200 ppp ou sur les PNG générés par rendu à 200 ppp. Les CLI PDF ont chacun leur moteur de rendu, chemin natif et éventuelle logique de repli ; ce n'est pas une comparaison isolée des poids. Tesseract et le prototype Paddle reçoivent des rendus externes. Le moteur produit passe sa propre admission et PDFCraft ; un refus n'est pas un défaut de reconnaissance mais bien un manque de couverture du parcours.
- Texte : NFC, espaces normalisés, Levenshtein au caractère et au mot, sensible à la casse. CER/WER agrégés par somme des distances / somme des tailles de référence ; ils peuvent dépasser 100 % et pénalisent aussi l'ordre. Exhaustivité : recouvrement des multiensembles de mots sans distinction de casse, sans pénaliser les insertions. Accents : occurrence exacte après normalisation et indépendamment de la casse. Champs : occurrences exactes avec frontières lexicales et accents, indépendamment de leur ordre, casse comprise dans la comparaison principale (le relevé PaddleX officiel ne distingue pas la casse) ; une valeur proche reste une erreur. Les champs sont des noms, adresses, dates ou références *inventés*. L'ordre est contrôlé par des paires d'ancres, pas par une annotation exhaustive de l'arbre de lecture.
- La reconstruction d'une ligne de tableau (valeurs retrouvées sur une même ligne) est un indicateur textuel distinct des coordonnées correctes ligne/colonne et du colspan. Un moteur sans grille ne peut pas être crédité d'une bonne grille. Les tableaux isolés peuvent être évalués séparément avec les modèles de structure.
- Pas de transcription humaine exhaustive des documents privés. Les couches texte accessibles sont des **références partielles**, parfois déjà de l'OCR, pas une vérité terrain ; le recouvrement ne mesure ni les scans sans couche texte, ni les ajouts erronés, ni le rappel de données personnelles. Le nombre de mots détectés ne vaut pas mesure de qualité. Pour arbitrer une mise en production, une vérité terrain confidentielle validée manuellement reste indispensable, surtout pour les cellules et champs sensibles.
- Les tests privés désactivent les appels réseau par filtre Linux seccomp hérité des processus et threads, vérifié par tentative de création d'une socket. Les téléchargements initiaux ne concernent que les poids et runtimes publics. Ne lancez pas de CLI en mode téléchargement avec un dossier confidentiel. Ne publiez pas les traces brutes d'une CLI ; le banc agrégé n'enregistre pas le texte de vos pièces.
- Mesures Linux x86-64, CPU AMD EPYC 9V74, neuf processeurs visibles, environ 9,7 Gio OS, Python 3.12.16 ; affinité par processus sur les exécutions principales, travail concurrent sur d'autres CPU, cache OS non vidé. Les RSS sont par processus ou observés sur le processus enfant selon le banc, pas un maximum d'empreinte système. Pas d'essai natif Windows ni de mesure avec GLiNER/WebView2 chargés sur 8 Gio. Les timings sont indicatifs pour comparer des variantes d'un même banc, pas un palmarès de latence universel.

## Reproduction

Dans un dossier de travail distinct du dépôt, Linux x86-64 (tester Windows séparément). Installer les polices DejaVu, Tesseract 5.5.0, libseccomp et les dépendances Python de laboratoire :

```bash
python -m venv ../ocr-lab
. ../ocr-lab/bin/activate
pip install -r requirements.txt
python generate.py ../ocr-synth
```

D'abord obtenir localement les modèles linguistiques publics `eng`, `fra` et `osd` de [tessdata_fast 4.1.0](https://github.com/tesseract-ocr/tessdata_fast/tree/4.1.0) et vérifier les SHA-256 de [baseline-assets.tsv](baseline-assets.tsv). Puis comparer le mode automatique sans OSD (PSM 3) et avec OSD (PSM 1) :

```bash
taskset -c 0 python bench.py synthetic ../ocr-synth ../baseline.json --tessdata /chemin/tessdata --repeats 3
```

Pour la pile produit, compiler l'exemple **existant**, en profil optimisé, dans une copie de PseudoCraft au commit audité. Avec les deux modèles exacts et la bibliothèque ONNX Runtime vérifiée, passer `--native /chemin/ocr_preview --models /chemin/modeles --ort /chemin/libonnxruntime.so.1.24.3` à `bench.py`. Le script intercepte la sortie de cet exemple, qui imprime du texte ; ne pas le lancer directement sur des pièces privées avec un terminal qui journalise. Distinguer une erreur de chargement technique d'un refus d'admission PDF.

```bash
cargo build --locked --release -p anonym-service --features ocr-preview --example ocr_preview
```

Paddle v6 (dans cet environnement Python de benchmark uniquement ; n'engage pas une intégration de Python dans PseudoCraft) :

```bash
python alt_paddle.py --weights ../weights --fetch
taskset -c 0 python alt_paddle.py --weights ../weights --synthetic ../ocr-synth --tier small --orient center --threads 1 --repeat 3 --output ../v6-small.json
```

Pour les variantes, changer `--tier` et `--orient` ; le téléchargement vérifie les SHA-256 et ne reçoit aucun chemin de corpus. Les scripts OCRia/Indra réutilisent des CLI locales déjà provisionnées. Voir leurs fichiers dédiés pour les pins, les options et l'installation. Exécuter `python -m unittest test_metrics` pour contrôler l'oracle des métriques indépendamment des moteurs.

Pour un corpus privé, préparer un répertoire séparé avec un fichier PDF par dossier `D01`, `D02`, etc. Utiliser uniquement `bench.py private`, `alt_private.py` ou `compare_private_cli.py` et écrire les résultats hors dépôt. La publication volontaire d'agrégats (et aucune sortie brute) reste une étape séparée.

### Rejouer PP-StructureV3 officiel (profil CPU réduit)

Comparateur indépendant du prototype ONNX, jamais requis côté utilisateur. Installer `paddleocr[doc-parser]==3.7.0`, `paddlex==3.7.2`, `paddlepaddle==3.3.1` et les dépendances de base dans un venv séparé. Le script épingle les noms de modèles et [le manifeste](structure-paddle.sha256) donne les empreintes des fichiers réellement chargés (cache d'environ 450 Mo, aucun poids inclus dans cette PR). Le profil laisse orientation/table actives (l’orientation des lignes s’active dans le sous-pipeline de tableau), utilise v6 small et SLANet+ pour les deux types de tableaux, désactive notamment les formules, graphiques et UVDoc. Les résultats ne sont donc pas ceux du profil « full » du fournisseur.

```bash
PADDLE_PDX_MODEL_SOURCE=BOS python structure_vendor.py --provision --cache "$PWD/../paddle-models"
LAB="$PWD"
(cd ../paddle-models/official_models && sha256sum -c "$LAB/structure-paddle.sha256")
taskset -c 0 python structure_vendor.py --cache "$PWD/../paddle-models" --synthetic ../ocr-synth --output ../paddle-structure.json
```

Ajuster le chemin du manifeste à son emplacement réel. Le premier appel reçoit uniquement un emplacement de cache ; l'appel d'évaluation interdit les sockets réseau. Les sources du profil sont décrites dans le [tutoriel officiel PP-StructureV3](https://www.paddleocr.ai/main/en/version3.x/pipeline_usage/PP-StructureV3.html). Ce comparateur sert à évaluer une architecture, pas à introduire le runtime Paddle/Python dans le portable Windows.

La mesure froide/chaude de l'API native utilise le composant stock dans le checkout audité, sans modifier ses sources. Depuis la copie de benchmark, avec `D` fixé au répertoire cargo `target/release` de la compilation précédente :

```bash
rustc --edition=2024 -O \
  --extern anonym_service="$(find "$D/deps" -name 'libanonym_service-*.rlib' | head -1)" \
  -L "dependency=$D/deps" \
  $(find "$D/build" -mindepth 2 -maxdepth 2 -type d -name out -printf '-L native=%p ') \
  native_timing.rs -o ../native-timing
```

Utiliser le seul build optimisé du commit audité (ne pas mélanger plusieurs variantes de bibliothèque dans le même `D`). L'observateur reçoit modèles, runtime et PDF synthétique, et ne retourne que trois durées et la série des quatre passages de la page. Les fichiers `alt_*.json`, `ocria_*.json`, `structure_vendor_*.json` et les métriques d'ablation contiennent uniquement des essais sur le corpus synthétique. Le fichier `private-aggregate.json` est le seul résultat détaillé dérivé des pièces privées ; il ne contient que compteurs et durées.

Pour l'ablation *même lecteur avec et sans correction d'orientation*, utiliser `orient_native.py` : corpus synthétique, répertoire ONNX du comparateur, binaire `ocr_preview`, modèles de la version stock, bibliothèque ORT stock, et chemin du résultat, dans cet ordre. Il redresse trois rasters fictifs avec le modèle ONNX LCNet, les réemballe temporairement en PDF simples et rejoue l'exemple natif. Aucun document privé n'est reconditionné pour forcer son admission.
