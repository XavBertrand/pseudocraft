# UVDoc : ablation CPU, hors produit

**Ne pas intégrer UVDoc à ce stade.** Il n'améliore aucun des trois cas face à l'affine légère. Sur la page inclinée de 4°, les deux retrouvent un champ exact, mais UVDoc prend environ 675 ms contre 63 ms pour l'affine et produit une transcription un peu moins fidèle. Sur la déformation perspective + courbure, le passage par UVDoc ne récupère aucun champ sur cet exemple : le même OCR était déjà presque exact sans correction. Ce petit essai ne tranche pas sur des photos de livres, de reçus pliés ou des scans de cahiers.

| Page synthétique | Brut : champs / erreurs car. | Affine : champs / erreurs car. | UVDoc : champs / erreurs car. | Affine / UVDoc chaud (ms) |
|---|---:|---:|---:|---:|
| Droite, contrôle négatif | 3/4 · 1/391 | 3/4 · 1/391 | 3/4 · 1/391 | 26 / 668 |
| Inclinaison 4° | 2/4 · 4/392 | 3/4 · 1/392 | 3/4 · 2/392 | 63 / 675 |
| Perspective + courbure sinusoïdale | 3/4 · 1/391 | 3/4 · 1/391 | 3/4 · 1/391 | 24 / 691 |

La session UVDoc s'initialise en 331 ms. Poids ONNX : 31,68 Mo. Pic RSS du processus de mesure : 554 Mio, incluant Python, OpenCV, le prétraitement, les tampons image et ONNX Runtime, mais pas le sous-processus Tesseract. Les durées de correction incluent l'adaptation des pixels ; ni l'encodage PNG ni la lecture Tesseract n'y sont inclus. [Résultats détaillés](results.json) : CER et WER par cas, ordre des ancres textuelles et temps OCR séparés. Une ancre manquante ou déformée peut faire baisser ce score sans prouver une inversion géométrique.

## Protocole

- Sources : `clean.png` et `skew4.png`, rendus du [générateur synthétique](../generate.py) à 200 ppp ; troisième cas construit depuis `clean` par homographie, fond gris et remappage vertical sinusoïdal de 42 px.
- La même image de page (1650×2200), la même définition de champ exact et le même OCR **Tesseract 5.5.0, LSTM OEM 1, PSM 6, fra+eng** sont utilisés pour les trois branches. Les profils n'ont pas accès aux zones manuelles : page entière, mêmes dimensions en sortie. Il ne s'agit pas d'une comparaison de moteurs OCR ou d'un essai PseudoCraft bout en bout.
- Affine : projection horizontale sur une miniature (600 px), recherche de −6° à +6° par demi-degré, pas de rééchantillonnage si le gain de projection est inférieur à 15 % ou l'angle inférieur à 1°. La correction estime −4° sur la page tournée, et rien sur les deux autres.
- UVDoc : [ONNX officiel PaddlePaddle et YAML, révision 3bcf535371727d11e783101f79a504c68848aae3](https://huggingface.co/PaddlePaddle/UVDoc_onnx/tree/3bcf535371727d11e783101f79a504c68848aae3), entrées image float32 CHW normalisées à [0,1] et restitution de l'image redressée. Ce graphe ne fournit ici **aucune carte inverse image vers PDF** : en cas d'intégration future, il faudra une transformation de coordonnées vérifiable pour une revue qui surligne la page source.
- Linux x86-64, AMD EPYC 9V74, Python 3.12.16, ONNX Runtime 1.24.3 CPU (un thread intra et inter-op), OpenCV 4.10.0, Tesseract borné à un thread OpenMP. Trois corrections par cas, médiane des deux répétitions après le premier appel. Aucun réseau pendant le passage sur les images, aucun PDF utilisateur.

## Reproduire

Générer le corpus et installer l'environnement du [test apparié](../matched-recognition/README.md) (mêmes versions Python/ORT/OpenCV). Déposer les poids et la configuration de la révision UVDoc ci-dessus dans `$MODELES` en les renommant `UVDoc.onnx` et `UVDoc.yml` ; le script contrôle leurs SHA-256. Utiliser les modèles Tesseract `tessdata_fast` 4.1.0 `fra` et `eng` du [manifeste](../baseline-assets.tsv).

```bash
export OPENBLAS_NUM_THREADS=1 OMP_THREAD_LIMIT=1 OMP_NUM_THREADS=1
python uvdoc-probe/run.py --weights "$MODELES" --synthetic "$SYNTHETIQUE" \
   --tessdata "$TESSDATA" --output /tmp/uvdoc-results.json
```
