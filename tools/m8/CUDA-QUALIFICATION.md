# Qualification GPU Windows locale (jeu synthétique public)

Ce banc ne lance ni ne modifie le comparatif **A/B/C CPU**. Il utilise
sept documents **du seul lot de développement** de la PR #39, avec le
même exécutable de qualification en mode CPU forcé puis CUDA. Le banc
ne télécharge rien, ne prend aucun document en argument et ne persiste
ni texte original, ni texte exporté, ni contexte de modèle. N'y soumettez
aucune donnée réelle. Ne partagez que `comparison.json`.

## Préparation

Sur Windows x64, dans PowerShell natif (pas dans WSL) : pilote NVIDIA
compatible, `nvidia-smi`, Python 3.11+ pour **le banc** seulement,
et toolchain MSVC/Rust du projet si vous compilez le banc. Fermez les
charges GPU concurrentes. Pour attribuer les compteurs sans ambiguïté,
le banc refuse plusieurs GPU physiques visibles. Les modèles et
bibliothèques doivent provenir du cache/pack vérifié de cette même
révision. Ne fournissez pas de DLL ou d'exécutable téléchargé ailleurs.

Depuis la branche CUDA intégrée, après vérification des packs et modèles :

```powershell
cargo build --locked --release -p anonym-core --features native,local-llm,cuda --example m8_cuda_qualification
python tools/m8/qualify-cuda.py --probe target/release/examples/m8_cuda_qualification.exe --gliner $GlinerDir --ort $OrtCpuDll --cuda-ort $OrtCudaDll --gguf $QwenGguf --qwen-worker $QwenCudaWorker --cuda-manifest $PackManifest --cuda-manifest-sha256 $PackManifestSha256 --out ./qualification-rtx
```

`$GlinerDir`, `$OrtCpuDll`, `$OrtCudaDll`, `$QwenGguf` et
`$QwenCudaWorker` désignent les fichiers installés et épinglés par le
candidat. Remplacez-les par vos chemins locaux si ces variables ne sont
pas définies. `$PackManifestSha256` est une empreinte vérifiée hors du
répertoire local. Le manifeste doit déclarer `ort_version: "1.24.3"`
et une table `files` qui associe à chaque nom de DLL/exécutable un objet
`{bytes, sha256}`. Tous les binaires du pack doivent être dans le même
dossier que ce manifeste. Aucun pack non publié ou non vérifié ne peut
être utilisé comme preuve. Les deux bras utilisent les mêmes poids, la même version
d'ORT et le même exécutable de test. Utilisez un dossier de rapport neuf.
Le test hôte (sans GPU) est :

```sh
python3 -m unittest discover -s tools/m8 -p test_qualify_cuda.py
```

## Lecture du résultat

Le rapport sépare l'état réellement utilisé par GLiNER/Qwen, les
détections, suggestions consultatives, décisions obligatoires et
remplacements dans les TXT écrits puis relus. La comparaison porte
sur chaque plage critique annotée et les octets restaurés : nouvelle
fuite critique, restauration non exacte, nouvelle fusion erronée,
substitution touchant une plage métier supplémentaire, changement
d'exportabilité ou CPU présenté comme CUDA invalident le résultat.
Des différences non bloquantes sont conservées pour examen. Le moteur
ne reçoit ni validation de revue ni réponse issue des annotations.
Un document bloqué n'est pas compté comme couvert.

Les temps sont des mesures locales par étage (un passage, sans
promesse statistique d'accélération). Le pic RAM est celui du
processus probe. La mémoire vidéo échantillonnée est un minorant :
globalement sur l'adaptateur, et pour le processus principal lorsque
NVIDIA le permet. La mémoire du worker Qwen n'est pas annexée au
compteur du processus principal et WDDM peut masquer les compteurs
par PID. Un provider ONNX CUDA enregistré peut conserver des
opérateurs CPU : la qualification ne prétend pas à un placement
exhaustif sur GPU.

## Qualification native distincte

Le banc TXT n'établit pas à lui seul la qualité OCR, la sécurité du
chargement des packs, l'annulation en cours de kernel, DPAPI, LPAC,
WebView2, ni la persistance après changement de document. Avant de
qualifier la PR, relever aussi séparément :

1. Application Windows fraîche en mode CPU forcé, sans pack CUDA et
   sans installer CUDA Toolkit/cuDNN : ouvrir les parcours TXT et
   PDF/OCR habituels, vérifier export et restauration exacte. La CI
   standard doit rester verte avec l'environnement CPU inchangé.
2. Sur le GPU et une bibliothèque vérifiée, choisir Auto. Comparer
   GLiNER, Qwen validation/augmentation, OCR et les chemins OCR
   orientation/SLANet+ **effectivement exercés** (aucun voyant « prêt »
   ne suffit). Rejouer le même jeu PDF synthétique natif
   `crates/anonym-service/examples/m7_pdf_end_to_end.rs` et les mêmes
   actifs épinglés contre CPU; vérifier les décisions, les protections,
   l'export et la restauration.
3. Vérifier les replis par scénario isolé : cache GPU absent et réseau
   bloqué, pilote incompatible (environnement réellement incompatible
   ou double de test explicitement signalé), budget VRAM insuffisant
   via une limite de test bornée. Aucun changement de pilote du poste,
   aucune allocation hostile de VRAM et aucun masquage de l'échec. Ne
   pas lancer d'inférence sur un pack volontairement non authentifié.
4. Lancer l'augmentation d'un document synthétique long, annuler puis
   ouvrir une autre révision/un autre document. Vérifier la réactivité,
   l'absence de résultats obsolètes, la revue inchangée et un export
   local réversible. Répéter pour la validation avec des ambiguïtés.
5. Provisionner uniquement les actifs explicitement autorisés ; couper
   le réseau de l'application **et** de son éventuel worker, relancer
   et vérifier les mêmes opérations hors ligne. Une installation
   préalable de modèle n'autorise aucun envoi lié au document.

Consigner le SHA de la branche, les empreintes des packs installés,
le pilote, les scénarios exécutés, les exceptions et les échecs.
N'annoncer ni qualification GPU réelle ni égalité numérique avec CPU
à partir de tests simulés.
