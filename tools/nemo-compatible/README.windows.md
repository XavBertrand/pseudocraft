# Candidat Windows NeMo-compatible : compilation et qualification technique

M8 reste le moteur par défaut. NeMo est expérimental. La qualification ne
consomme ni le lot indépendant final ni des documents privés. Les preuves
Windows sont à rattacher au SHA exact du candidat : la présence du script ne
signifie pas qu'un essai Windows a réussi.

## Résultat observé sur le témoin natif long

Sur `8a4f5d6`, le [job Windows](https://github.com/XavBertrand/pseudocraft/actions/runs/48678732112/job/149623595702)
a validé le build, les empreintes des modèles et les trois parcours WebView2 :
M8 par défaut, NeMo référence et NeMo juridique français. Les
[preuves synthétiques](https://github.com/XavBertrand/pseudocraft/actions/runs/48678732112/artifacts/16473741109)
ne contiennent ni données privées ni fichiers de modèles.

**Limite de Qwen 1.5B observée.** Sur le témoin natif long, la détection et
la validation ont terminé. La génération d’augmentation a été tronquée et
rejetée par le schéma (`AugmentationTruncated` et `AugmentationSchema`).
L’analyse est restée incomplète (`InvalidOutput`) et aucun export n’a été
écrit. Ce résultat n’est ni une qualification de la restauration de ce
témoin, ni un verdict général sur la couverture métier ou sur d’autres
modèles.

La qualification native distingue deux preuves : le refus sans écriture sur
le témoin long avec une réponse tronquée injectée de manière déterministe,
et l’export puis la restauration octet pour octet du témoin court commun
avec WebView2, avec GLiNER2 et Qwen réels. Les deux contrôles doivent passer
sur le SHA candidat. Le succès du témoin court n’efface pas l’échec réel de
Qwen sur le témoin long.

## Compiler localement sous Windows 11 x64

Depuis un clone sur un disque Windows local : PowerShell 7.4+, Node.js 24 x64,
Rust MSVC 1.95, Visual Studio Build Tools 2022 avec C++ et Windows SDK, et
Microsoft Edge WebView2 Evergreen. Python 3.11+ sert à la **préparation de
distribution**, jamais à l'exécution du moteur.

    git fetch origin feat/nemo-compatible-engine
    git switch --detach origin/feat/nemo-compatible-engine
    git rev-parse HEAD
    rustup toolchain install 1.95.0-x86_64-pc-windows-msvc --profile minimal
    pwsh -NoProfile -File ./scripts/build-portable-windows.ps1 -AllowPythonLauncherFallback

Pour tester un candidat déjà qualifié, substituer son SHA exact à
`origin/feat/nemo-compatible-engine`. Le script existant assemble
l'application, ONNX Runtime vérifié et PDFium confiné ; le ZIP portable ne
contient pas de poids. Lire le chemin exact affiché par le script en fin de
build : `PseudoCraft-Windows-x64-Portable-DEV.zip`. Extraire intégralement
l’archive et lancer son `PseudoCraft.exe`.

## Modèles privés, sans publier un pack GLiNER2

Qwen 1.5B Q4_K_M utilise la release d'actif déjà autorisée et le cache de M8 ;
ne pas héberger une seconde copie. Le pack GLiNER2 est un pack distinct :
aucune URL de téléchargement active ne doit être inventée tant que
l'autorisation de publication n'a pas été donnée. La qualification préinstalle
les octets autorisés dans le cache exact, sans contournement de son contrôle
d'intégrité. Pour une préparation locale, reproduire l'export FP32 avec le
checkpoint et le convertisseur strictement épinglés dans
[le processus N2/N3](../../.github/workflows/nemo-gliner2-ab.yml) et les
empreintes de la qualification ; ne pas utiliser une autre conversion
uniquement parce que son nom est identique. Un poste qui dispose déjà des
fichiers validés n'a besoin ni du convertisseur ni d'une connexion pour
analyser des documents. Suivre la
[recette du pack privé](README.models.md#préparer-puis-importer-le-pack-privé),
décompresser le ZIP éventuel, puis sélectionner le dossier via **Importer GLiNER2**
dans les options du moteur NeMo. Le GGUF Qwen existant peut être téléchargé
après sélection explicite du moteur ou importé comme pour M8, avant de couper
le réseau.

## Ce que couvre le workflow Windows

- Build Tauri MSVC avec dépendances verrouillées et moteur M8 par défaut.
- Provisionnement préalable uniquement : convertisseur Python/PyTorch avec le
  checkpoint exact, comparaison A/B et empreintes des trois fichiers installés.
  Windows utilise CPython x64 3.12.10 pour cette préparation uniquement,
  dernière version 3.12 proposée par le runner. Les octets de modèle exigés
  restent les mêmes que ceux qualifiés sous Linux avec Python 3.12.16.
  Si l'exporteur Windows produit des octets différents, arrêt sans modifier les
  pins ; il faut alors préparer les mêmes octets sur un hôte d'export qualifié.
- Exécutable Windows lancé dans WebView2 et piloté par EdgeDriver signé : revue
  TXT historique par défaut sans Qwen, puis revue NeMo dans chacun des deux
  profils, progression native de détection, validation et augmentation.
  Le contrôleur d'interface utilise uniquement Python standard et ne réalise
  aucune inférence. L'environnement Python de conversion est supprimé avant
  son utilisation.
- Blocage Windows Firewall du flux sortant du programme exact et du binaire
  de test natif, sans couper les connexions du runner ni des autres processus.
  Les modèles sont préinstallés au moment de ce test, sans service d'inférence.
  Ce blocage vise NeMo ; le témoin M8 par défaut précède le blocage de
  l’application pour conserver son scénario de démarrage habituel.
- Deux tests Rust Windows séparés, chacun ciblé par son nom : export écrit,
  réouverture et restauration exacte via le stockage protégé DPAPI avec les
  deux modèles réels, et refus sans écriture d’une réponse tronquée injectée.
  Les trois scénarios WebView2 restent requis. Le pilote de dialogue Save
  historique n’est pas modifié.
- Noms de scénarios, états, SHA et verdicts uniquement dans l'artéfact ; pas de
  contenu de document, modèle, DLL, binaire ni fichier d'export.
