# M6D : aperçu hybride des tableaux dans la revue PDF

Dans PseudoCraft sous Windows, importer le PDF et ouvrir **Détails et
options**. Le **Diagnostic de lecture** indique si SLANet+ a été sollicité :
modèle absent ou invalide, exécution sans grille exploitable, associations
non vérifiées, ou grille proposée avec le nombre de cellules renseignées.
Chaque essai indique la région (zone de contenu, zone de texte, page entière ou tableau proposé),
ses dimensions en pixels, la partie redimensionnée dans l'entrée 488 × 488,
le nombre de cellules et de fusions avant filtrage, le nombre de boîtes
valides, et la cause du rejet ou de l'acceptation. Le diagnostic n'expose
ni texte, ni image, ni chemin. Des cellules prédites mais rejetées ne
signifient pas que le modèle n'a rien détecté.
L'entrée **Aperçu du tableau** n'apparaît que si une proposition est retenue.
Une cellule « Non renseignée » n'est pas affirmée vide.

L'aperçu ne modifie ni le texte de la revue ni les exports. Il est masqué
après correction du texte. Le texte en repli reste disponible en cas
d'incertitude. L'export Markdown structuré n'est pas activé dans cette
itération ; raccorder la structure à l'export requiert la qualification
du résultat et son rattachement à la révision pseudonymisée.

## Modèle local facultatif

Sur un poste autorisé, télécharger le [fichier ONNX officiel épinglé](https://huggingface.co/PaddlePaddle/SLANet_plus_onnx/resolve/7dbe640e127602bf506815e822c09758de73c482/inference.onnx)
(PaddlePaddle SLANet+, [fiche du modèle](https://huggingface.co/PaddlePaddle/SLANet_plus),
annoncée sous Apache-2.0). Dans **Options → Modèles locaux → SLANet+**, choisir **Importer un fichier ONNX**.
L'application contrôle sa taille et son empreinte avant installation ; le nom
du fichier sélectionné est libre. Les installations manuelles existantes dans
`%USERPROFILE%\.pseudocraft\models\ocr\slanet-plus.onnx` restent reconnues.
Taille : 7 782 138 octets. SHA-256 :

```text
7790c0c13ce064782c9d22ebeb16b4da8216f83d3ba576da962c106ef58386da
```

Effectuer une nouvelle importation après installation. Pas de téléchargement
depuis le produit, pas de redistribution. Une absence ou un échec du modèle
n'empêche jamais la lecture du document.

## Chemin de lecture

1. PDFium confiné : la preuve vectorielle est prioritaire lorsque toutes
   les correspondances géométriques et textuelles de la grille sont établies.
   Les requêtes LPAC existantes, leurs bornes et leurs validateurs ne changent pas.
2. En l'absence de grille prouvée, SLANet+ propose lui-même les rangées et les
   boîtes, même sur une page déclarée ambiguë ou sans grille de départ.
   Jusqu'à deux recadrages sont déduits des positions disponibles (bande
   de contenu, puis zone de texte si différente), avant le repli pleine page.
   Si la page entière échoue mais fournit au moins trois boîtes valides,
   une seule nouvelle inférence peut être lancée sur leur enveloppe avec
   marge, à condition que ce recadrage soit nettement plus petit et ne
   répète pas un essai précédent. Les boîtes du premier essai ne servent
   qu'à localiser le recadrage, jamais à attribuer un texte. Si le recadrage
   est écarté, le diagnostic explique pourquoi.
   Aucun gabarit ni position annotée à l'entrée.
   Le décodage suit le repère du [décodeur PaddleOCR](https://github.com/PaddlePaddle/PaddleOCR/blob/main/ppocr/postprocess/table_postprocess.py).
3. Le texte natif positionné est préféré lorsqu'il concorde à la même
   position avec le texte OCR existant. Une ligne OCR fusionnée peut être
   divisée en cellules natives uniquement si l'ensemble des fragments, avec
   le même ordre de lecture, représente la ligne complète. En cas de
   divergence sur une cellule bien localisée, au plus six relectures OCR
   de petites zones sont autorisées : seul un accord exact permet de
   proposer le texte natif dans l'aperçu.
4. Si plusieurs textes ou cellules se recouvrent, si une valeur ne peut
   pas être placée, ou si les sources se contredisent après relecture, le
   diagnostic signale le refus de la proposition. Les cellules sans contenu
   confirmé sont signalées ; aucune valeur n'est créée. Les fusions
   horizontales et verticales sont conservées si elles forment une grille
   cohérente et que les positions les corroborent ; elles ne sont jamais
   décomposées en cellules fictives. Les hauteurs ne sont pas supposées
   constantes. Le diagnostic distingue notamment une structure interrompue,
   une grille hors des limites prises en charge (32 × 12), des rangées
   incomplètes, une fusion invalide et des boîtes insuffisantes pour prouver
   une fusion ou placer une rangée ou colonne. La présence d'un jeton de
   cellule ne prouve pas qu'elle est vide ou lisible. Les tableaux multiples et les rotations OCR non nulles
   restent hors qualification. Le modèle ne produit aucun texte.
5. Le calcul de structure reste dans l'aperçu. Il n'est pas relancé lors
   de l'approbation de la transcription et n'entre pas dans l'empreinte
   du texte de revue, la persistance ou le moteur d'export.

## Vérification synthétique

`cargo test --locked -p anonym-service --features ocr-preview --lib`
exerce notamment la page sans grille préalable, les erreurs de position,
les collisions, les désaccords texte/nombres et l'absence du modèle.
Le test d'interface vérifie le diagnostic et la conservation du texte.

Le test facultatif `real_model_full_page` exécute le modèle réellement, sur
la page fictive complète, avec des lignes OCR jointes simulées. Il mesure
la localisation automatique et l'affectation de 18 fragments à leur vraie
cellule, mais **pas** la qualité de l'OCR de page entière. Le test
`real_model_feature_crops` vérifie séparément le graphe ONNX sur trois
recadrages connus : 20 cellules dont deux sans texte imprimé, 20 cellules
sur des lignes de hauteurs différentes, et 17 cellules dont trois
fusions (une horizontale et deux verticales). Les trois grilles de
5 × 4 sont correctement décodées ; cela ne qualifie pas la localisation
automatique sur un PDF arbitraire.

```bash
python research/layout-md/m6d-smoke-input.py /tmp/m6d-smoke
export M6D_ORT=/chemin/vers/libonnxruntime.so.1.24.3
export M6D_MODEL=/chemin/vers/slanet-plus.onnx
export M6D_PAGE=/tmp/m6d-smoke/full.png
export M6D_LINES=/tmp/m6d-smoke/full.json
export M6D_FEATURES=/tmp/m6d-smoke
cargo test --locked -p anonym-service --features ocr-preview --lib real_model_full_page -- --ignored
cargo test --locked -p anonym-service --features ocr-preview --lib real_model_feature_crops -- --ignored
```

Ce test n'exécute PDFium hors confinement que pour la fabrication d'une
fixture publique entièrement synthétique. Le parcours de l'application
n'a pas de repli non confiné. Aucun résultat n'est présumé sur le PDF privé.

## Transcription : privilégier le natif corroboré

Le parcours PDFium de secours Windows réutilise la requête confinée et le
validateur borné `NativeV1` du diagnostic. La même fusion s'applique à la
revue et à sa relecture avant pseudonymisation ; SLANet+ reste facultatif
et n'intervient ni dans le texte présenté ni dans la révision productrice.

- À position unique, le texte natif remplace l'OCR s'il rend compte de
  la ligne entière (Unicode NFC et espaces uniquement). Les fragments
  éloignés sur une même ligne peuvent retrouver leur propre position,
  sans constituer pour autant une grille.
- En cas de divergence simple, une relecture OCR de l'union des deux
  boîtes peut corroborer tout le texte natif (six essais au plus par
  page, dans les limites du recadrage existant). Dans les autres cas,
  le texte OCR demeure et la divergence est signalée. Un passage
  illisible n'est pas remplacé automatiquement par une couche PDF.
- L'ordre entre les lignes OCR, les passages raster et les marqueurs
  d'illisibilité sont préservés. La couverture reste à vérifier ; le
  chemin strict PDFCraft et son OCR ciblé ne changent pas. Hors de ce
  chemin, l'OCR initial reste en pleine page faute de preuve exhaustive
  de la couverture native. Le repli sans grille reste utilisable.
- Aucun changement au worker, au confinement LPAC, à l'IPC, aux
  modèles, à la persistance ou aux formats d'export.

## Pilote : lire avec la grille, pas après elle

Si l'association directe échoue sur des lignes entremêlées, une grille
SLANet+ déjà validée géométriquement peut guider une lecture locale.
Un recadrage supplémentaire peut aussi être proposé à partir de rangées
partageant des alignements répétés ; ces alignements ne certifient pas un
tableau. Les propositions restent bornées et les recadrages équivalents
sont écartés. Aucun format ni nombre de colonnes n'est présupposé.
Les garde-fous du décodeur (notamment la limite de 32 × 12) restent actifs.

- Une ligne qui déborde sur plusieurs cellules d'une même rangée est
  confrontée aux fragments natifs positionnés et à l'OCR dans l'intersection
  cellule/ligne lorsqu'il manque du natif (au plus 16 essais par page).
  Il faut retrouver la ligne entière, chiffres et ponctuation compris, dans
  l'ordre, sinon l'aperçu s'abstient.
- Une cellule peut contenir plusieurs lignes distinctes. Les chevauchements,
  les positions concurrentes et les fragments natifs non appariés restent
  des raisons de refus. Une valeur répétée à deux endroits reste présente
  aux deux endroits. Une cellule non renseignée n'est pas certifiée vide.
- La lecture avant pseudonymisation ne change pas. Le pilote n'écrit que
  l'aperçu dans la revue : ni export structuré, ni modification du worker,
  du protocole IPC ou des modèles. Le diagnostic indique quand l'aperçu
  est issu de la lecture guidée et le nombre de lectures de cellule tentées.

Les tests comparatifs utilisent les mêmes boîtes synthétiques avant/après :
le cas OCR de rangées fusionnées passe d'un refus à six cellules exactes,
dont trois montants correctement associés et une cellule multiligne.
Le cas mixte inclut un en-tête fusionné, un emplacement non renseigné,
un montant répété et une lecture raster ciblée. Les cas adverses de
couverture (valeur incorrecte, recadrage sans texte, natif non apparié,
boîtes concurrentes) restent refusés. Ce test isole l'association : les
boîtes et résultats OCR y sont contrôlés, pas prédits. Les tests sur le
vrai ONNX synthétique qualifient séparément le détecteur et la topologie,
et non le pipeline Windows sur tout document.

## Plusieurs tableaux par page et pilote Table Transformer

La revue accepte une liste d'aperçus issus de la géométrie déjà qualifiée
par le worker. Chaque tableau doit en plus retrouver ses occurrences
textuelles à leur position. Une région incertaine ne bloque pas une région
disjointe, et des revendications qui se recouvrent ou réutilisent une
occurrence sont écartées. Deux cellules contenant la même valeur à des
positions différentes restent distinctes. Le parcours SLANet+ antérieur
reste inchangé et peut encore ne proposer qu'un seul tableau.

Le pilote isolé `research/layout-md/table_transformer_pilot.py` sépare
détection des régions et proposition des cellules. Une grande région
prédite qui recouvre deux îlots de contours ne fusionne pas les deux
tableaux. Chaque îlot est examiné séparément, avec deux marges et
correspondance unique entre cellules et rectangles peints. Un rectangle
vide doit rester visible dans la structure, au même titre qu'un rectangle
avec du texte. Le compte rendu ne contient ni texte, ni image, ni coordonnées.

Ce pilote n'est pas chargé par l'application. Ses rectangles viennent
d'une fixture ou d'une mesure indépendante en pixels, **pas** d'une
attestation LPAC. `GeometryV1` expose des traits et peut s'abstenir sur la
page entière ; il ne faut donc pas présumer que le worker fournit les
rectangles nécessaires sur un PDF réel. Le pilote reste fermé si les
preuves manquent. Avant activation : qualifier ces preuves via le worker
réel, intégrer le modèle et son post-traitement sans Python, mesurer la
mémoire et la latence sous Windows et qualifier scans/sans bordures.
Aucun changement des commandes IPC, de la transcription ni des exports.

### Rejouer le pilote hors ligne

Préparer un environnement de recherche Python avec PyTorch CPU 2.8,
torchvision 0.23, transformers 4.53.3, timm 1.0.19, Pillow, NumPy et
PyMuPDF (utilisé par le post-traitement). Télécharger à l'avance
`config.json` et `model.safetensors` dans chacun des répertoires
`det` et `structure` sous le dossier des modèles :

- [Détection Microsoft, révision 2357cbe](https://huggingface.co/microsoft/table-transformer-detection/tree/2357cbe2b5a5d1c03e54f32764f06058933b65ab)
- [Grille Microsoft v1.1 All, révision 7587a7e](https://huggingface.co/microsoft/table-transformer-structure-recognition-v1.1-all/tree/7587a7ef111d9dcbf8ac695f1376ab7014340a0c)
- [Post-traitement Microsoft épinglé](https://github.com/microsoft/table-transformer/blob/16d124f616109746b7785f03085100f1f6247575/src/postprocess.py)
  à fournir comme fichier Python local.

Le script vérifie les empreintes des poids et du post-traitement. Aucun
poids ni binaire n'est distribué. Ensuite, depuis la racine du dépôt :

```bash
python research/layout-md/make_table_transformer_fixture.py /tmp/tatr-fixture
python research/layout-md/table_transformer_pilot.py \
  --image /tmp/tatr-fixture/three-tables.png \
  --rectangles /tmp/tatr-fixture/rectangles.json \
  --models /chemin/vers/les-modeles --reference /chemin/vers/postprocess.py
(cd research/layout-md && python -m unittest -v test_table_transformer_pilot)
```

Le test contrôlé vérifie trois îlots, une détection qui en recouvre deux,
les collisions, les fausses cellules et les rangées réellement vides. Un
refus d'un îlot n'est pas une perte de texte. Un résultat positif avec des
boîtes injectées ne vaut pas qualification du modèle ni du portable.

Résultat de ce pilote (CPU Linux) : le détecteur sépare correctement les
trois régions de la fixture à trois tableaux, mais le contrôle strict
n'en accepte encore aucune. Le cas réel couvre le tableau visé mais
s'abstient également : une proposition surnuméraire recouvre encore de
l'encre, et l'autre marge n'est pas stable. Ce résultat est distinct du
premier diagnostic, qui mesurait la correspondance avec les rectangles
et les repères sans imposer cette vérification raster supplémentaire.

## Essai Windows : Table Transformer local et export Markdown pseudonymisé

Sur Windows, le parcours de revue tente d'abord la preuve vectorielle
existante. En son absence, il peut utiliser les deux graphes Table
Transformer épinglés avec le runtime ONNX déjà installé. Le détecteur
sépare les régions (au plus six par page) ; les régions qui se
recouvrent sont écartées. Une proposition de grille n'est pas une
preuve : seules les associations uniques des lignes du texte de revue
et les bordures corroborées dans le rendu peuvent fournir des cellules
à l'export. Le modèle ne voit que des pixels. Une hypothèse non vérifiée
peut être consultée dans la revue, mais n'alimente pas l'export.

Le diagnostic indique si les modèles locaux sont utilisables et
combien de grilles sont proposées et corroborées. L'application n'a
besoin ni de Python ni de connexion à Hugging Face. Le worker PDFium
reste confiné et ses requêtes ne changent pas.

### Préparer une seule fois les deux modèles ONNX

Reprendre les deux révisions Microsoft indiquées ci-dessus. Télécharger
`config.json` et `model.safetensors` dans les sous-dossiers `det` et
`structure` d'un dossier local, sur un poste autorisé. La conversion
n'envoie aucun document et ne télécharge rien. Aucun poids Microsoft
n'est redistribué par cette PR.

Depuis WSL, utiliser Python 3.12 x86-64 et ces versions (Python sert
uniquement à préparer les deux fichiers) :

```bash
python3.12 -m venv ~/pseudocraft-tatr
source ~/pseudocraft-tatr/bin/activate
pip install --index-url https://download.pytorch.org/whl/cpu torch==2.8.0 torchvision==0.23.0
pip install transformers==4.53.3 timm==1.0.19 onnx==1.19.1 numpy==2.5.4 protobuf==7.36.2 safetensors==0.8.0

profile_win=$(cmd.exe /c 'echo %USERPROFILE%' | tr -d '\r')
cache="$(wslpath "$profile_win")/.pseudocraft/models/ocr/table-transformer"
python scripts/prepare-table-transformer.py --source /chemin/vers/les-poids-source --output "$cache"
```

Le script vérifie les sources et les graphes, et refuse d'écraser des
ONNX existants ou d'installer un export dont le SHA-256 diffère. L'essai
qualifié de la conversion utilise CPython 3.12.16 sous Linux x86-64 ;
un environnement incompatible échoue au contrôle d'empreinte. Les deux
fichiers attendus sont `detector.onnx` (115 705 192 octets) et
`structure.onnx` (115 829 897 octets). Ils ne sont pas inclus dans le ZIP.

### Utiliser l'export

Réimporter l'original, comparer la transcription à l'image, corriger
au besoin, puis lancer la pseudonymisation. Dans le sélecteur d'export
du document OCR, choisir **Markdown (.md)**. Une grille ou des offsets
non corroborés, notamment après une correction ou une substitution qui
traverse des cellules, ne sont pas imposés : le texte pseudonymisé
reste disponible sans grille forcée. Le fichier ne contient ni pixels
du PDF source, ni texte brut recopié depuis l'aperçu. Vérifier le résultat
avant tout partage : la pseudonymisation n'est pas une garantie
d'anonymat et un OCR peut manquer des informations.

### Quand une grille est proposée mais non corroborée

Le diagnostic indique la cause : région en conflit, structure incohérente,
texte sans cellule unique, bordures non corroborées ou cellule sans texte
dont l’image n’est pas blanche. Les raisons sont limitées à des libellés ;
le diagnostic ne recopie aucun contenu du PDF.

Dans l’aperçu seulement, le texte natif positionné est préféré à une
relecture locale. Si aucun fragment natif ne peut être rattaché à une cellule
et que ses quatre bordures sont visibles, l’application peut relire l’intérieur
avec le moteur OCR existant. Le travail est borné à 24 essais par page. Cette
lecture ne modifie pas le texte à pseudonymiser et n’établit pas à elle seule une
preuve pour l’export Markdown. En cas de doute, l’export conserve le texte
pseudonymisé sans inventer d’association.

Deux régressions synthétiques couvrent le matricule non libellé et l’adresse
dont le code postal est collé à un résidu OCR dans un en-tête scolaire. Le test
vérifie aussi la restauration à l’identique et l’absence de ces détections sans
le contexte attendu. Ces règles ne démontrent ni la couverture de tous les
identifiants ni la cohérence de tous les alias sur un document réel.

### Vérification des lignes qui traversent plusieurs cellules

Si les rails prédits ne sont pas corroborés, chaque rail peut être rapproché
d’un trait continu du rendu local (au plus 12 pixels, et moins sur une grille
serrée). Deux traits plausibles, un trait discontinu ou un recadrage vers un
autre tableau ne sont pas acceptés. Toutes les bordures sont revérifiées après
le recalage, notamment autour des cellules fusionnées.

Une ligne OCR qui traverse des cellules d’une même rangée peut être répartie
si les fragments natifs positionnés ou une relecture OCR de chaque intersection
rendent exactement les mêmes mots dans le même ordre. Accents, ponctuation
et chiffres doivent correspondre. Rien n'est ajouté au texte d’origine ; une
séparation entre cellules devient un saut de ligne et les offsets sont
recalculés. Le Markdown n’utilise que les fragments ainsi rattachés au texte
pseudonymisé. Si un contrôle échoue, l’application conserve le texte et ne
présente la grille qu’à titre de proposition. Les PDF dont les glyphes natifs
ont déjà été validés conservent leurs offsets d’origine.

Les cellules à fond coloré ne nécessitent plus toutes un trait noir : un
changement de fond continu et de même sens de part et d’autre d’une séparation
peut aussi la corroborer. Un segment vectoriel attesté par le worker peut
appuyer la mesure raster ; il ne remplace jamais une séparation visible.
Pour cette voie, il faut aussi des fragments positionnés dans plusieurs
rangées et colonnes. Une subdivision qui traverse du texte natif, deux
séparations concurrentes, ou une cellule supposée vide dont le fond n’est pas
uniforme entraîne l’abstention. Aucun changement de contrat IPC ni de modèle.

### Reconstruire sans imposer les rangées du modèle

La localisation Table Transformer reste le point de départ. Le candidat
rectangulaire utilise le rendu confiné existant dans un cadre agrandi
de 3,5 % de chaque côté (limité à la page) et exige que la structure
reste ancrée à la région détectée. Un contour fermé de type rectangle
peut venir d'une cellule jointive ou d'une rangée séparée : dans ce
second cas il faut des partitions de colonnes visibles et cohérentes
sur plusieurs rangées. Un espace entre rangées n'est jamais une cellule.
La méthode n'utilise pas les rangées prédites lorsque ces preuves suffisent.

Une séparation isolée ne suffit pas, et le rapprochement des lignes
et cellules reste nécessaire avant promotion vers le Markdown. Les
emplacements sans contour ne deviennent vides que si l'image et le
texte le confirment. En cas d'incertitude, la proposition reste dans
l'aperçu et le texte est conservé. Pas de nouveau modèle ni de
changement au confinement, au protocole IPC ou au format d'export.

Lorsque les contours ont été reconstruits à partir du rendu, la région
tableau peut préférer le texte natif à l’OCR pleine page. Le courtier doit
avoir reçu un inventaire d’images complet, sans image sur cette région.
Chaque fragment positionné doit avoir une et une seule cellule, contenir
une trace visible au rendu et ne pas chevaucher un autre fragment.
L’intérieur des cellules est contrôlé contre l’encre non expliquée. Une
zone non couverte, un calque concurrent, un fond non vérifiable ou une
ligne qui traverse le cadre font conserver le chemin prudent existant.

La projection remplace le bloc du tableau seulement, avant la relecture
et la pseudonymisation. Le reste de la transcription garde ses lignes et
leur ordre. Les offsets sont recalculés ; le Markdown utilise la projection
approuvée et signale les divergences possibles entre texte natif et OCR.
L’OCR ciblé reste un complément du chemin de repli, pas la source
prioritaire du texte de chaque cellule.

### Quantités positionnées dans un PDF natif

Une série de valeurs entières alignées en colonne, chacune en face d’une
désignation unique, peut localiser les tableaux sans le modèle de détection.
Ce signal ne suffit pas à lui seul : chaque association doit aussi disposer
de deux cellules distinctes sur la même rangée dans les contours visibles.
Les blocs adjacents peuvent rester séparés. Une rangée sans quantité
n’est jamais complétée par un zéro ou par une valeur voisine.

Le chemin utilise les fragments natifs et le même contrôle d’image que les
autres tableaux. L’export utilise uniquement la projection revue puis
pseudonymisée. Si des quantités repérées n’ont pas pu être rattachées, le
diagnostic distingue ce qui reste à vérifier. Aucun motif de pseudonymisation
ni modèle OCR ne change sur cette voie.
