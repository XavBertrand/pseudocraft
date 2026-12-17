# N4–N6 · qualification avant remplacement

La crate Rust isolée porte la validation, l’admission, l’augmentation,
la réconciliation et la sortie `final_entities`. Aucune liaison à M8,
aucun moteur de substitution, aucune donnée privée. Les prompts et
données amont proviennent de NeMo Anonymizer
`9fbf71351c4a5b9c94334eb655e6c8f6f7579bc9`, sous
[Apache-2.0](licenses/NeMo-Anonymizer-Apache-2.0.txt).

## Rejeu déterministe

1. Décompresser le ruban N1 synthétique épinglé avec `n46_fixture.py`.
   Son contenu peut être reproduit à partir de l’archive N1 originale via
   `n46_replay_prepare.py` exécuté dans l’environnement Python NeMo gelé.
   Les 12 réponses brutes et les empreintes des prompts proviennent des
   captures d’inférence. Le détecteur d’entrée est lui aussi capturé
   pour isoler strictement les décisions algorithmiques.
2. Exécuter le binaire Rust avec `nemo-replay TAPE_JSON OUTPUT_JSON`.
   Toute divergence de prompt ou de nombre d’appels est bloquante ;
   l’outil compare également les résultats intermédiaires et finaux.
3. Générer séparément les témoins `n46_controlled.py --nemo CHECKOUT
   --out OUTPUT_JSON` avec le véritable NeMo. Ils exercent notamment un alias
   dupliqué, une reclassification, le maintien d’un groupe de chevauchement
   au-delà du plafond nominal, les replis et une augmentation avec deux
   occurrences exactement ancrées, puis une correction.

## Qwen local

Le workflow ciblé `nemo-final-entities.yml` qualifie à nouveau les deux
graphes et le binaire exact via A/B/C, puis lance la chaîne Rust
GLiNER2 → regex → validation → augmentation → réconciliation hors réseau
sur deux sources N1 fixées, avec Qwen/llama-server épinglés et le même
template/paramétrage que N1. L’empreinte des prompts et les différences
de génération sont enregistrées séparément des résultats de rejeu.
Aucun graphe, poids, exécutable ni document réel dans les artefacts.

## Périmètre

Ce port couvre le profil NeMo N1 à un seul alias local, les regex intégrées
et leurs routes, et les formes de réponses exercées (dont JSON Markdown
et la récupération du cas tronqué N1). Il ne prétend pas remplacer
intégralement la combinaison Python Marko et `json_repair`, les plugins
Python de regex arbitraires, ni les modes DataDesigner externes.
Une réponse irrécupérable ne devient pas automatiquement un rejet.
Pas de portage de substitution, Windows ou qualification métier ici.
