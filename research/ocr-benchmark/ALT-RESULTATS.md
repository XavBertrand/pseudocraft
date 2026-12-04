# Complément expérimental : Paddle local sur CPU

Les valeurs détaillées sont conservées dans les JSON `alt_*.json` ; elles ne contiennent aucun texte reconnu ni donnée fournie par l’utilisateur.

| Chaîne | Champs exacts | CER | WER | Init. à froid (ms) | Page chaude médiane (ms) | Pic RSS (Mio) | Poids (Mo) |
|---|---:|---:|---:|---:|---:|---:|---:|
| Small | 65/80 | 30,3 % | 42,9 % | 691 | 608 | 405 | 31,0 |
| Small + LCNet | 73/80 | 7,6 % | 14,9 % | 441 | 924 | 407 | 37,8 |
| Medium | 68/80 | 30,8 % | 37,4 % | 936 | 5025 | 718 | 138,6 |
| Medium + LCNet | 76/80 | 7,1 % | 9,6 % | 1157 | 3315 | 722 | 145,4 |
| DocLayoutV3 + Small + SLANet+ + LCNet | 73/80 | 7,5 % | 14,9 % | 1635 | 4457 | 1485 | 176,1 |

Les mêmes trois quarts de tour passent de 4/12 à 12/12 champs avec Small + LCNet. LCNet classe les 12 pages correctement sur ce micro-corpus (y compris les neuf pages sans quart de tour). Ce résultat n’est pas une garantie pour un scan réel pauvre en texte, un PDF multipage, ou un document retourné en miroir.

### Champs exacts par page synthétique

| Page | Small | Small + LCNet | Medium | Medium + LCNet | DocLayoutV3 + Small + SLANet+ + LCNet |
|---|---:|---:|---:|---:|---:|
| clean | 4/4 | 4/4 | 4/4 | 4/4 | 4/4 |
| columns | 8/8 | 8/8 | 8/8 | 8/8 | 8/8 |
| degraded | 2/4 | 2/4 | 3/4 | 3/4 | 2/4 |
| en-columns | 8/8 | 8/8 | 8/8 | 8/8 | 8/8 |
| left270 | 0/4 | 4/4 | 0/4 | 4/4 | 4/4 |
| merged | 11/12 | 11/12 | 11/12 | 11/12 | 11/12 |
| mixed | 4/4 | 4/4 | 4/4 | 4/4 | 4/4 |
| right90 | 4/4 | 4/4 | 4/4 | 4/4 | 4/4 |
| ruled | 10/12 | 10/12 | 11/12 | 11/12 | 10/12 |
| skew4 | 4/4 | 4/4 | 4/4 | 4/4 | 4/4 |
| unruled | 10/12 | 10/12 | 11/12 | 11/12 | 10/12 |
| upside180 | 0/4 | 4/4 | 0/4 | 4/4 | 4/4 |

### Reconstitution des tableaux

Lors du probe à partir des zones produites par DocLayoutV3, SLANet+ a reconnu les trois grilles (avec bordures, sans bordures, et en-tête fusionné sur trois colonnes). Cette validation de géométrie ne doit pas être confondue avec l’association de données.

| Page tableau | Cellules par rangée | Fusion colspan=3 | Champs justes dans la bonne cellule | Lignes OCR non associées dans la zone table |
|---|---|---|---:|---:|
| merged | [1, 3, 3, 3, 3, 3] | Oui | 11/12 | 0 |
| ruled | [3, 3, 3, 3, 3] | Non | 10/12 | 0 |
| unruled | [3, 3, 3, 3, 3] | Non | 10/12 | 0 |

Le classificateur LCNet prend 7,6 ms/page en médiane dans Small + LCNet. Dans la chaîne documentaire, le layout est l’étape dominante (2744 ms/page) ; sur les trois pages tableau, structure + association prennent 121 à 199 ms après reconnaissance. Charger le routeur de tableaux à la demande cible clairement le bon poste.

Détail Medium + LCNet : noms 23/23, adresses 23/23, dates 11/11, références 19/23. Mots exacts présents (hors ordre) 573/585, mots accentués présents 149/150, paires d’ancres dans l’ordre 45/48. Cela mesure le texte, pas le rappel du pseudonymiseur.

**Conclusion.** Priorité à l’orientation et à la structuration adaptative plutôt qu’à une substitution de poids généralisée. Tester Small avec LCNet sur plus de documents ; réserver le parseur de tableaux aux zones qui en ont besoin, avec revue des lignes ou cellules ambiguës. Mesurer séparément la restitution des colonnes et la consommation cumulée à côté de WebView2 et GLiNER. Medium n’est pas retenu pour la voie rapide sur ces seules mesures.

## Protocole et reproductibilité

Les résultats de cet addendum utilisent uniquement les **12 pages synthétiques** à 200 ppp de `generate.py`, couvrant texte FR/EN, quarts de tour, inclinaison de 4°, bruit, tableaux et document mixte. Les PNG sont vus comme des images : « mixte » signifie OCR du rendu complet dans cette expérience, pas fusion avec le texte natif. Aucun résultat de PDF métier n’est présent ici.

Matériel virtualisé Linux x86-64, noyau 6.18.64, AMD EPYC 9V74, 9 processeurs logiques visibles, 9,7 Gio de mémoire visible, sans swap. Ce n'est pas le poste Windows 8 Go et GLiNER/WebView2 ne tournent pas dans le processus. Python 3.12.16 et ONNX Runtime 1.22.1, **CPUExecutionProvider**, deux threads intra-op et un thread inter-op par session, OpenCV un thread. Chaque combinaison est lancée dans un nouveau processus : initialisation = création des sessions et lecture du vocabulaire, hors démarrage de Python/imports. Trois exécutions par page, premières durées conservées dans les JSON, « chaud » = médiane des deux répétitions suivantes, puis médiane sur les 12 pages. Les durées incluent lecture/décodage PNG, prétraitement, orientation éventuelle, détection, reconnaissance et restitution géométrique éventuelle ; elles **n’incluent pas** le rendu PDF. Le pic RSS inclut Python et toutes les sessions d’un processus, pas les autres services. Hôte partagé actif : la dispersion est indicative, et la différence des latences entre deux processus ne constitue pas un coût marginal causal du seul modèle. Le coût de l’orientation est disponible séparément.

Les scripts ne téléchargent rien pendant l’inférence. Les poids sont des ONNX officiels PaddlePaddle (fiches sous licence Apache-2.0) et les révisions / SHA-256 poids + YAML sont dans `alt_models.json`. Télécharger hors corpus, puis déconnecter le réseau avant inférence :

```bash
python -m venv ~/venv-ocr-alt
. ~/venv-ocr-alt/bin/activate
pip install -r alt_requirements.txt
# Générer le corpus via generate.py depuis l'environnement décrit dans README.md.
python alt_paddle.py --weights ~/modeles-ocr --fetch
export OPENBLAS_NUM_THREADS=1 OMP_NUM_THREADS=1
for tier in small medium; do
  for policy in off center; do
    python alt_paddle.py --weights ~/modeles-ocr --synthetic ~/ocr-synth \
      --tier "$tier" --orient "$policy" --threads 2 --repeat 3 \
      --output "alt_${tier}_${policy}.json"
  done
done
python alt_structure.py --weights ~/modeles-ocr --synthetic ~/ocr-synth \
  --threads 2 --repeat 3 --output alt_structure.json
```

Le couple v6 utilise une détection DB (côté maximal 960 px ; seuillage repris du YAML, rectangles dilatés approximatifs propres à ce banc) et un décodage CTC sur lignes recadrées. `center` signifie PP-LCNet x1.0 (côté court 256 puis recadrage 224×224), correction par quart de tour. Ce modèle **ne corrige pas** l’inclinaison fine. Le probe documentaire enchaîne PP-LCNet, PP-DocLayoutV3 800×800, PP-OCRv6 Small et SLANet+ 488×488 sur les zones « table ». Il utilise le rang exporté par DocLayoutV3 et n’efface pas les lignes hors des blocs ; celles-ci sont ajoutées à la fin. Il associe chaque ligne reconnue à une cellule par son centre, sans inventer ni compléter les valeurs. **Ce n'est pas une reproduction de PP-StructureV3**, notamment absence de UVDoc, SLANeXt, RT-DETR-L (cellules) et heuristiques multi-blocs de PaddleX. Le port Rust envisageable porte autant sur ces transformations, la mémoire et les boîtes que sur l’appel ONNX. Aucun test natif Rust/Windows des scripts Python n’a été réalisé.

CER et WER micro-agrégés par distance de Levenshtein, texte NFC avec blancs regroupés. Les champs sont comptés par occurrence de la vérité terrain si leur chaîne complète est trouvée avec bornes lexicales, en conservant la casse, les accents et l'ordre des caractères. Leur présence dans le texte ne démontre ni leur localisation dans la bonne colonne ni leur détection effective par GLiNER. Les JSON d’origine n’incluent pas toutes les nouvelles métriques fines du script (sous-types, couverture des mots, paires d’ancres) ; ne pas assimiler ces métriques non mesurées à un zéro.

### Exemples entièrement synthétiques

- Petite variante, table bordée : `TEST-0O51I` devient `TEST-0051I`, et `TEST-316I0` devient `TEST-31610`. Le nombre de cellules peut être exact alors que l’identifiant est faux. Sur table à en-tête fusionnée, le premier passe pourtant intact : le recadrage joue un rôle.
- Page floutée et bruitée : `Chloé Modélac` reste exact, mais `16 rue des Éprouvettes` devient `16 ruedesÉprouvettes`, et `TEST-Q055I` devient `TEST-Q0551`. Une substitution de caractère et la perte d’espaces menacent la recherche des entités même si leur zone est détectée.
- Deux colonnes : dans le modèle Small, toutes les valeurs ciblées FR et EN sont présentes, mais l’algorithme de lignes traverse de gauche à droite d’une colonne à l’autre (par ex. `Alpha du registre → Bêta du registre → Camille Exemple`). Le rang de DocLayoutV3 exporté, utilisé seul, ne rétablit pas non plus systématiquement la lecture colonne par colonne.

[Bases ONNX, choix de l’éditeur](https://huggingface.co/blog/PaddlePaddle/pp-ocrv6) · [PP-LCNet orientation](https://huggingface.co/PaddlePaddle/PP-LCNet_x1_0_doc_ori_onnx) · [DocLayoutV3 ONNX](https://huggingface.co/PaddlePaddle/PP-DocLayoutV3_onnx) · [SLANet+ ONNX](https://huggingface.co/PaddlePaddle/SLANet_plus_onnx) · [Implémentation amont du décodage de tableau](https://github.com/PaddlePaddle/PaddleOCR/blob/main/ppocr/postprocess/table_postprocess.py).
