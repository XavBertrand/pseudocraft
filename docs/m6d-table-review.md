# M6D : aperçu hybride des tableaux dans la revue PDF

Dans PseudoCraft sous Windows, importer le PDF et ouvrir **Détails et
options**. Le **Diagnostic de lecture** indique si SLANet+ a été sollicité :
modèle absent ou invalide, exécution sans grille exploitable, associations
non vérifiées, ou grille proposée avec le nombre de cellules renseignées.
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
annoncée sous Apache-2.0). Le nommer `slanet-plus.onnx` et le placer dans
`%USERPROFILE%\.pseudocraft\models\ocr\`, à côté des modèles OCR actuels.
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
   Un seul recadrage de contenu est déduit des positions disponibles, puis
   la page entière sert de repli. Aucun gabarit ni position annotée à l'entrée.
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
   confirmé sont signalées ; aucune valeur n'est créée. Les fusions explicites,
   les tableaux multiples et les rotations OCR non nulles ne sont pas
   qualifiés. Le modèle ne produit aucun texte.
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
`real_model_smoke` vérifie séparément le graphe ONNX sur un recadrage connu.

```bash
python research/layout-md/m6d-smoke-input.py /tmp/m6d-smoke
export M6D_ORT=/chemin/vers/libonnxruntime.so.1.24.3
export M6D_MODEL=/chemin/vers/slanet-plus.onnx
export M6D_PAGE=/tmp/m6d-smoke/full.png
export M6D_LINES=/tmp/m6d-smoke/full.json
cargo test --locked -p anonym-service --features ocr-preview --lib real_model_full_page -- --ignored
```

Ce test n'exécute PDFium hors confinement que pour la fabrication d'une
fixture publique entièrement synthétique. Le parcours de l'application
n'a pas de repli non confiné. Aucun résultat n'est présumé sur le PDF privé.
