# M6D : aperçu hybride des tableaux dans la revue PDF

Dans PseudoCraft sous Windows, importer un PDF qui ouvre la revue de lecture.
Si une proposition de grille est disponible, ouvrir **Détails et options**, puis **Aperçu du tableau**.
Les valeurs proviennent du texte affiché, jamais du modèle. La grille
est une aide de lecture et ne fait pas partie du texte exporté. Dès que
le texte est corrigé, la proposition n'est plus affichée. Une page sans
grille conserve son texte et les avertissements usuels de couverture.

## Modèle facultatif pour le secours

Sur un poste autorisé, télécharger le [fichier ONNX officiel épinglé](https://huggingface.co/PaddlePaddle/SLANet_plus_onnx/resolve/7dbe640e127602bf506815e822c09758de73c482/inference.onnx)
(PaddlePaddle SLANet+, [fiche du modèle](https://huggingface.co/PaddlePaddle/SLANet_plus),
annoncée sous Apache-2.0). Le nommer `slanet-plus.onnx` et le placer dans
`%USERPROFILE%\.pseudocraft\models\ocr\`, à côté des modèles OCR actuels.
Taille : 7 782 138 octets. SHA-256 :

```text
7790c0c13ce064782c9d22ebeb16b4da8216f83d3ba576da962c106ef58386da
```

Effectuer une nouvelle importation après installation. Il n'y a pas de
téléchargement ni de redistribution du modèle par l'application. Un
modèle absent, altéré ou non chargeable ne bloque jamais la lecture du
document et n'assouplit aucun contrôle. Modèle chargé au premier candidat
utilisable, sur le runtime CPU existant (un thread intra et inter).

## Limites de cette première intégration

- Priorité à la grille vectorielle : les indices PDFium passent par les
  requêtes LPAC bornées et les validations existantes. La grille est
  affichée seulement si chaque cellule simple correspond à une occurrence
  unique du texte de la revue, au même emplacement. L'inventaire natif
  non qualifié ne remplace jamais silencieusement le texte.
- Sinon, SLANet+ confirme ou rejette un rectangle candidat localisé
  automatiquement par les alignements du texte. Il n'est pas appliqué
  à toute la page. Pour ce parcours, régularité des rangées, géométrie
  du texte et découpe doivent être compatibles ; la sortie du modèle
  n'est pas utilisée pour inventer les relations ou affecter des nombres.
- Le texte natif déjà vérifié reste prioritaire. Le chemin mixte déjà
  qualifié continue à lire par OCR la zone raster disjointe. La lecture
  OCR de page entière reste le repli quand le texte natif ne peut pas
  être établi : ce changement ne qualifie pas à lui seul la couverture
  du texte natif PDFium sur les documents complexes.
- Pas de nouvelles affirmations pour les cellules vides ou fusionnées,
  les tableaux multiples, les rotations OCR non nulles ou les structures
  qui ne donnent pas de candidat régulier. Aucun gain n'est encore
  démontré sur le PDF privé à l'origine de M6D.
- Aucun changement des formats IPC, du confinement, du texte canonique,
  des révisions ou des exports. Le Markdown structuré pseudonymisé et
  son instantané restent des travaux ultérieurs.

## Vérifier l'intégration

`cargo test --locked -p anonym-service --features ocr-preview --lib`
couvre notamment le refus des structures tronquées/fusionnées et la
conservation d'occurrences distinctes de la même valeur. Les tests de
l'interface vérifient que l'aperçu ne modifie pas le texte et disparaît
après correction.

Le test facultatif `real_model_smoke` utilise `M6D_ORT` (runtime épinglé),
`M6D_MODEL` (fichier ONNX épinglé) et `M6D_CROP` (PNG synthétique).
Pour reproduire le contrôle local du modèle, générer
`native_salary_borderless` avec `research/layout-md/corpus.py`, rendre à
144 dpi et recadrer sur le premier tableau, avec 12 pixels de marge.
Lancer ensuite :

```bash
cargo test --locked -p anonym-service --features ocr-preview --lib real_model_smoke -- --ignored
```

La sortie attendue du modèle est 5 rangées et 4 colonnes. Ce contrôle
isole le modèle ; il ne valide pas la localisation automatique ni la
prise en charge des cellules vides par l'application.
