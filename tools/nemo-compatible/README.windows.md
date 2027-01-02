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

La correction de l’ancrage intervient **après** le décodage et la validation
du schéma `AugmentedEntities`. Un second prompt peut réparer une proposition
bien formée mais introuvable dans la source. Il ne répare pas une réponse dont
le JSON est irrécupérable ou le schéma invalide. Le décodeur peut normaliser
certains JSON balisés ; c’est indépendant de cette nouvelle tentative. Aucun
export n’est écrit si l’analyse est incomplète.

## Preuves Windows

Le [run sur `882fe5a64a10d83fad3f6bb79478bb3db627ea3d`](https://github.com/XavBertrand/pseudocraft/actions/runs/48724711280/job/149779329104)
a réussi l’export natif du témoin court avec les vrais modèles, la réouverture
du stockage DPAPI et la restauration octet pour octet. Le courriel est masqué
et le montant reste inchangé. Le courriel seul ne démontre pas une contribution
propre à NeMo : il peut être couvert par une règle indépendante. Le refus
déterministe du témoin long (sans fichier ni nouvel historique d’export) et les
trois parcours WebView2 ont aussi passé. [Artefact de preuve](https://github.com/XavBertrand/pseudocraft/actions/runs/48724711280/artifacts/16493166243).
Cette réussite ne qualifie ni l’export du témoin long avec Qwen réel, ni la
qualité métier sur de vrais dossiers.

L’instrumentation de qualification, absente du build normal, enregistre
uniquement des phases, numéros d’appels, compteurs, motifs et durées. Le taux de
répétition est la proportion d’octuplets de tokens déjà apparus ; il peut
inclure la répétition normale d’un format JSON, et ne suffit pas à attribuer
une cause au plafond de génération. Le témoin long réel sert à mesurer,
pas à imposer une réponse du modèle ni à créer un export.

## Compiler localement sous Windows 11 x64

Depuis un clone sur un disque Windows local : PowerShell 7.4+, Node.js 24 x64,
Rust MSVC 1.95, Visual Studio Build Tools 2022 avec C++ et Windows SDK, et
Microsoft Edge WebView2 Evergreen. Python 3.11+ sert à la **préparation de
distribution**, jamais à l'exécution du moteur.

    git fetch origin feat/nemo-compatible-engine
    git switch --detach 882fe5a64a10d83fad3f6bb79478bb3db627ea3d
    git rev-parse HEAD
    rustup toolchain install 1.95.0-x86_64-pc-windows-msvc --profile minimal
    pwsh -NoProfile -File ./scripts/build-portable-windows.ps1 -AllowPythonLauncherFallback

Utiliser uniquement un SHA dont les preuves Windows sont disponibles. Le script existant assemble
l'application, ONNX Runtime vérifié et PDFium confiné ; le ZIP portable ne
contient pas de poids. Lire le chemin exact affiché par le script en fin de
build : `PseudoCraft-Windows-x64-Portable-DEV.zip`. Extraire intégralement
l’archive et lancer son `PseudoCraft.exe`.

### Depuis WSL (build Windows natif)

Installer les mêmes outils **côté Windows** et le toolchain Rust MSVC via
PowerShell Windows. L’interopérabilité WSL doit rendre `pwsh.exe` accessible ;
WSL doit disposer de `git` et `rsync`. Dans un clone propre :

```bash
git fetch origin feat/nemo-compatible-engine
git switch --detach 882fe5a64a10d83fad3f6bb79478bb3db627ea3d
git status --short  # aucune modification pour reproduire ce SHA
./scripts/build-portable-windows-from-wsl.sh --python-exe 'C:\chemin\vers\python.exe'
```

Utiliser le chemin de Python 3.11+ **côté Windows**. Le script copie
l’arbre de travail sur le lecteur Windows et appelle le build PowerShell.
Le ZIP et son SHA-256 sont affichés, sous `target/portable-windows/build-*/`.
La préparation du ZIP peut nécessiter le réseau ; l’analyse est locale et
hors ligne après provisionnement.

## Modèles privés, sans publier un pack GLiNER2

Qwen 1.5B Q4_K_M utilise la release d'actif déjà autorisée et le cache de M8 ;
ne pas héberger une seconde copie. Le pack GLiNER2 est un pack distinct :
aucune URL de téléchargement active ne doit être inventée tant que
l'autorisation de publication n'a pas été donnée. La qualification préinstalle
les octets autorisés dans le cache exact, sans contournement de son contrôle
d'intégrité. Pour une préparation locale, reproduire l'export FP32 avec le
checkpoint et le convertisseur strictement épinglés dans
[le processus N2/N3](https://github.com/XavBertrand/pseudocraft/blob/04a9f180c3d0b7ffab8f77d5c833211015ca47ce/.github/workflows/nemo-gliner2-ab.yml) et les
empreintes de la qualification ; ne pas utiliser une autre conversion
uniquement parce que son nom est identique. Un poste qui dispose déjà des
fichiers validés n'a besoin ni du convertisseur ni d'une connexion pour
analyser des documents. Suivre la
[recette du pack privé](README.models.md#préparer-puis-importer-le-pack-privé),
décompresser le ZIP éventuel, puis sélectionner le dossier via **Importer le pack local GLiNER2**
dans les options du moteur NeMo. Le GGUF Qwen existant peut être téléchargé
après sélection explicite du moteur ou importé comme pour M8, avant de couper
le réseau.

Dans **Options → Modèles locaux → Moteur de détection**, choisir
**PseudoCraft M8 (par défaut)** ou **NeMo-compatible (expérimental)**.
Pour NeMo, choisir **NeMo de référence** ou **Juridique français**. Une fois
les deux modèles disponibles, désactiver les téléchargements automatiques
sans un clic. Une analyse NeMo incomplète bloque l’export et ne
se replie pas sur M8.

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

## Profil Qwen optimisé (qualification ciblée)

La référence N7/N8 reste le commit
[`a0a32e170073a9de7ef4133cbc1852deb43ab774`](https://github.com/XavBertrand/pseudocraft/actions/runs/48728547540/job/149791975283).
La branche `feat/nemo-qwen-compact` ne relance pas cette qualification :
elle utilise une fois les mêmes deux témoins et les vrais modèles dans le
test natif Windows avec réseau sortant bloqué, sans nouveau corpus.

Dans NeMo, **Profil de génération NeMo** sélectionne soit la référence,
soit **Génération optimisée pour Qwen**. Ce choix est indépendant du
profil métier (de référence ou juridique français). M8 et le mode de
génération NeMo de référence restent les valeurs par défaut. Le modèle,
les catégories, l’ancrage, l’admission, la réconciliation et les gardes
sont communs. Le profil optimisé emploie des consignes et exemples courts,
du JSON, une grammaire dédiée à chaque tâche et le décodage glouton.

Critères fixés avant l’exécution : appels réels de validation et
d’augmentation sur les deux témoins ; JSON brut conforme et fin normale
pour chaque appel ; toutes les décisions requises présentes exactement
une fois ; au moins une proposition sensible correctement ancrée sur le
témoin long ; conservation des montants et protection des mentions
annotées dans les exports ; octets écrits conformes à l’aperçu, puis
restauration exacte après réouverture. Le rapport sépare ancrages nouveaux
et déjà couverts, décisions jugées et non jugées, et traces techniques.
Un échec de ces critères ne justifie ni un changement du moteur de
référence, ni une nouvelle variante du profil.

### Qwen3 4B Instruct 2507 / Q4_K_M (profil compact, optionnel)

Le modèle d’origine [Qwen, révision b79a0e6](https://huggingface.co/Qwen/Qwen3-4B-Instruct-2507/blob/b79a0e62a051eebdd801742a4a70bbaac6b38747/LICENSE) est sous Apache-2.0. La [conversion Q4_K_M de Bartowski](https://huggingface.co/bartowski/Qwen_Qwen3-4B-Instruct-2507-GGUF/blob/ae44f08e1392f39c0e474af10c3ff8355c8b6688/Qwen_Qwen3-4B-Instruct-2507-Q4_K_M.gguf) n’est pas un GGUF officiel Qwen ; le fichier annonce le modèle amont et Apache-2.0. Les révisions, la taille et les empreintes exactes sont dans `qwen3-4b-2507.json`. Aucun poids n’est publié ni inclus dans le ZIP.

Le moteur vérifie l’empreinte des poids et celle de `tokenizer.chat_template`. Pour une requête sans outil ni historique, ce template donne un tour utilisateur suivi de l’en-tête assistant, sans système implicite ni bloc de raisonnement. Le runtime vérifie les tokens de début/fin de tour (151644/151645) et l’arrêt EOG ; aucun BOS n’est inséré. L’architecture `qwen3` (36 couches, dimensions 2560) est prise en charge par le llama.cpp embarqué dans `llama-cpp-sys-2` 0.1.161. Les prompts compacts, le contexte de 16 384 tokens, la sortie plafonnée à 2 048 tokens, l’échantillonnage glouton sous GBNF et le pipeline NeMo restent inchangés.

Pour provisionner les poids, hors de l’application et sans traiter de document :

```powershell
python tools/nemo-compatible/provision_assets.py .\modeles --only qwen3 --fetch
```

Dans **Options → Modèles locaux**, sélectionner **NeMo-compatible** et **Qwen3 4B Instruct 2507**, puis **Importer le GGUF local Qwen3** et choisir le fichier vérifié. Le pack GLiNER2 reste à importer séparément. Ce modèle utilise toujours le profil compact et une absence de modèle ne déclenche aucun repli silencieux. Le réglage de génération Qwen2.5 est conservé si l’utilisateur y revient ; M8 reste le moteur par défaut. L'application n'accède pas au dépôt de poids et l'inférence se fait hors ligne.

La qualification native ciblée utilise les deux témoins synthétiques déjà figés, sans requête réseau du binaire testé. CPU : temps noyau + utilisateur par témoin (inclut analyse, export et restauration si effectués). RAM : pic cumulé de l’ensemble de la mémoire résidente du processus de test, non un pic indépendant pour chaque témoin.
