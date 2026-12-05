# Comparaison appariée : reconnaisseurs Paddle v5 Latin et v6 Small

**Garder le v5 Latin comme reconnaisseur général.** À pixels identiques, le v6 Small lève deux confusions de référence sur trois variantes du même tableau, mais il dégrade le texte global, perd une référence sur le scan bruité et augmente le coût CPU/mémoire. Un deuxième avis ciblé sur des identifiants ambigus mérite un test indépendant sur un corpus plus large. Un désaccord doit être signalé, pas tranché automatiquement par la version la plus récente.

## Mesures

| Mesure sur les mêmes 159 crops | Paddle v5 Latin mobile PseudoCraft | Paddle v6 Small |
|---|---:|---:|
| Champs exacts sur le bon crop | 71/80 | 76/80 |
| Noms / adresses / dates | 23/23 · 23/23 · 11/11 | 23/23 · 23/23 · 11/11 |
| Références exactes | 14/23 | 19/23 |
| Lignes entièrement exactes | 148/159 | 146/159 |
| CER micro, hors erreurs d'ordre | 0,29 % (11/3805) | 0,58 % (22/3805) |
| WER micro, hors erreurs d'ordre | 2,22 % (13/585) | 5,47 % (32/585) |
| Mots accentués présents | 150/150 | 143/150 |
| Inférence ORT chaude, médiane par crop | 38,1 ms | 47,1 ms |
| Init. session + vocabulaire | 64 ms | 521 ms |
| Pic RSS du processus de mesure | 191 Mio | 241 Mio |
| Poids ONNX | 7,90 Mo | 21,16 Mo |

Les 6 récupérations v6 sont les **deux mêmes références** sur les trois variantes de tableau, pas six références indépendantes. La troisième référence erronée du v5 dans ces tableaux demeure erronée dans le v6. Sur le scan dégradé, le v5 est à 4/4 et le v6 à 3/4. Les deux tests sont exactement appariés par SHA-256 des pixels et des dimensions des crops, pour chacune des 12 pages. Les JSON [v5](v5.json) et [v6](v6.json) contiennent les mesures par page et la réussite de chaque champ synthétique (sans texte reconnu). Aucun crop n'a été refusé pour sa taille.

| Cas synthétique | v5 | v6 Small |
|---|---:|---:|
| clean | 4/4 | 4/4 |
| columns | 8/8 | 8/8 |
| degraded | 4/4 | 3/4 |
| en-columns | 8/8 | 8/8 |
| left270, right90, upside180 (relevés avec rotation connue) | 12/12 | 12/12 |
| merged | 9/12 | 11/12 |
| mixed (titre inclus comme image) | 4/4 | 4/4 |
| ruled | 9/12 | 11/12 |
| skew4 (inclinaison connue corrigée) | 4/4 | 4/4 |
| unruled | 9/12 | 11/12 |

## Ce que l'essai isole

- Les PNG sont rendus depuis les douze PDF synthétiques du [générateur du benchmark](../generate.py) à 200 ppp. Les crops proviennent des coordonnées de construction et des métriques DejaVu, avec rembourrage de bord ; le titre PDF natif a un rectangle fixe. Les quarts de tour sont annulés selon la vérité terrain et l'inclinaison de 4° est corrigée par une seconde interpolation bicubique. Aucune page fournie par l'utilisateur n'est utilisée.
- On compare les **reconnaisseurs**, pas les détecteurs. Le regroupement des lignes, l'orientation, le tri multicolonne, l'association aux cellules et l'exhaustivité en production ne sont pas mesurés. Un bon crop est donné aux deux moteurs, pas sélectionné après coup.
- Le v5 charge le fichier ONNX exact de PseudoCraft, son alphabet embarqué et un blanc CTC. Il utilise la conversion luma entière PseudoCraft, un filtre Triangle séparable reproduit en Python (pas une preuve de parité bit à bit avec la lib Rust), une hauteur de 48, le ratio conservé, le plafond 2048 et un padding nul à droite après normalisation dans [-1, 1]. Le v6 charge l'ONNX officiel et son alphabet YAML et adopte le contrat PaddleX 3.7.2 pour une ligne : BGR, resize bilinéaire OpenCV à hauteur 48, largeur dynamique jusqu'à 3200, padding nul après normalisation dans [-1, 1]. L'égalité des pixels est vérifiée **avant** les prétraitements propres à chaque moteur.
- Les distances d'édition se calculent ligne par ligne, puis s'agrègent ; Unicode NFC et espaces regroupés. Un champ exact conserve accents, casse et identifiant et doit appartenir à la bonne ligne oracle. La présence d'un mot accentué s'évalue sans la casse et n'implique pas que la ligne entière soit exacte.
- Linux x86-64, noyau 6.18.64, hôte virtualisé AMD EPYC 9V74, Python 3.12.16, ONNX Runtime **1.24.3 CPUExecutionProvider**, un thread intra et inter-op, OpenCV un thread. Chaque modèle a son propre processus. Trois inférences par crop préparé, la première exclue des médianes chaudes. Les latences excluent le rendu, la génération des crops, leur prétraitement et le décodage CTC : le coût Python simulant le filtre Rust ne biaise donc pas la comparaison. Le pic RSS inclut Python et les imports. Ce n'est pas une mesure Windows/WebView2 + GLiNER ni une prévision de l'expérience de l'utilisateur.

## Rejouer

Depuis `research/ocr-benchmark`, installer dans un environnement isolé :

```bash
python -m pip install numpy==2.3.5 opencv-contrib-python==4.10.0.84 \
   onnxruntime==1.24.3 Pillow==13.0.0 PyYAML==6.0.2 PyMuPDF==1.26.6 psutil==7.2.2
python generate.py /tmp/pseudocraft-matched-synthetic
```

Placer, hors dépôt, les fichiers correspondant aux [actifs officiels v5](https://www.modelscope.cn/models/RapidAI/RapidOCR/resolve/v3.10.0/onnx/PP-OCRv5/rec/latin_PP-OCRv5_rec_mobile.onnx) et à la [révision épinglée v6 Small](https://huggingface.co/PaddlePaddle/PP-OCRv6_small_rec_onnx/tree/b8f84f0b80c529de40b4fbb3544b84fa7233a513) : `latin_PP-OCRv5_rec_mobile.onnx`, `PP-OCRv6_small_rec.onnx` (fichier `inference.onnx`) et `PP-OCRv6_small_rec.yml` (fichier `inference.yml`). Les sommes de contrôle sont vérifiées dans le script. Seuls ces poids et configurations sont téléchargés pour préparer le test ; le runner Linux interdit les sockets pendant l'évaluation.

```bash
export OPENBLAS_NUM_THREADS=1 OMP_NUM_THREADS=1 PYTHONDONTWRITEBYTECODE=1
for engine in v5 v6; do
  python matched-recognition/run.py --engine "$engine" \
      --weights "$HOME/ocr-matched-models" --synthetic /tmp/pseudocraft-matched-synthetic \
      --output "/tmp/pseudocraft-matched-$engine.json"
done
```
