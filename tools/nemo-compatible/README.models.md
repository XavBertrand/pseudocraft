# N8 technique : modèles pour le candidat NeMo

Le moteur par défaut M8 ne requiert pas GLiNER2. Le moteur NeMo utilise
GLiNER2 FP32 et le même Qwen GGUF que M8, sans copie supplémentaire et sans
serveur ni client Python à l'exécution. Qwen n'est provisionné pour NeMo
qu'après sélection explicite du moteur ; les deux options d'assistance M8
ne changent pas. Une absence ou une corruption du pack n'autorise ni une
analyse NeMo partielle ni un repli vers M8.

## Provenance et redistribution

- Le [model card Fastino épinglé](https://huggingface.co/fastino/gliner2-privacy-filter-PII-multi/blob/59894c087cb2923b01f337d4ee72f6ff84d5bdd6/README.md)
  indique Apache-2.0. Son SHA-256 a été vérifié sur les octets amont ;
  `assets.json` épingle les fichiers du snapshot et le checkpoint exact.
  L'arbre épinglé n'annonce aucun fichier LICENSE ou NOTICE autonome.
- Le texte Apache-2.0, l'attribution Fastino, la carte amont inchangée et
  la description des modifications de conversion accompagnent le pack
  préparé (redistribution de l'œuvre modifiée : section 4). La configuration
  amont nomme `microsoft/mdeberta-v3-base` ; sa
  [fiche modèle Microsoft](https://huggingface.co/microsoft/mdeberta-v3-base)
  déclare MIT. La notice Microsoft et le texte MIT sont inclus. Fastino
  ne précise pas la révision historique de ce pré-entraînement ; les graphes
  convertissent uniquement son checkpoint combiné épinglé, sans charger
  de poids Microsoft distincts.
- Les graphes encoder/head reproduisent les SHA-256 du rapport A/B du
  run N4–N6 `48628931183` sur `af748e9` ; le tokenizer est copié sans
  modification du snapshot Fastino. ONNX opset 17, FP32 CPU, source
  Safetensors épinglée, aucun fichier de données ONNX externe.
- Qwen réutilise le [manifeste M8 validé](../m8/contextual-model.json) :
  même révision, même GGUF, empreinte et avis Apache-2.0 conservés.
- Rien n'est publié. Le champ `release` du manifeste GLiNER2 reste nul.
  Une archive distincte explicitement autorisée devra être publiée sur
  une release GitHub PseudoCraft puis épinglée par dépôt, tag, nom,
  longueur et SHA-256 pour activer le téléchargement automatique.
  Aucune URL inexistante n'est contactée et l'application ne contacte
  pas le fournisseur amont.

## Préparer puis importer le pack privé

Générer sur un poste de développement les graphes de référence avec le
workflow [N4–N6](https://github.com/XavBertrand/pseudocraft/blob/04a9f180c3d0b7ffab8f77d5c833211015ca47ce/.github/workflows/nemo-final-entities.yml)
(étapes de provisionnement et `gliner2_ab.py`) et les mêmes dépendances.
Les graphes sont obtenus une fois, hors de l'arbre Git. À partir du dossier
de graphes et du snapshot privés correspondants :

```bash
python tools/nemo-compatible/build_gliner2_pack.py \
  --graphs "$NEMO_GRAPHS" --checkpoint "$GLINER2_SNAPSHOT" \
  --output "$HOME/pseudocraft-gliner2-fp32-v1"
```

Le script ne télécharge rien. Il valide les empreintes des trois fichiers
et la carte amont ; une conversion donnant un SHA différent est refusée,
même si elle réussit les tests fonctionnels. Il imprime les tailles
et empreintes réelles. Un nom de sortie `.zip` prépare l'archive privée
(stored, octets reproductibles à entrées égales) et son empreinte, sans
publication. Pour un futur pack public, inclure les tailles exactes
observées avec les empreintes des graphes avant d'épingler la release.

Sous Windows, sélectionner le moteur NeMo puis **Importer le pack local GLiNER2**
et choisir le dossier préparé (décompresser d'abord si ZIP). Le cache
vérifie l'intégrité et installe le paquet complet dans
`%USERPROFILE%\.pseudocraft\models\gliner2\fp32-v1\`. En qualification
sur un profil de test isolé, le même dossier vérifié peut être préparé à
cet emplacement avant lancement ; l'application contrôle les mêmes
empreintes, sans dérogation. L'absence de release n'affecte pas un cache
valide. Qwen est acquis via son pack M8 déjà publié si les téléchargements
sont autorisés, ou importé via le chemin manuel M8 existant.

La génération/conversion et la préparation des dépendances sont des outils
de développement uniquement. Aucun poids ne doit être ajouté à Git ou au
ZIP logiciel. Ne fournir à ces outils que des graphes et des modèles, pas
des documents utilisateurs.
