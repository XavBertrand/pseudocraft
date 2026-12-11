# PseudoCraft : build CPU-only ou CPU + CUDA

## Frontières et dépendances auditées

| Couche | CPU-only | CPU + CUDA |
|---|---|---|
| Desktop Tauri / crates Rust | `experimental`; inclut le runtime Qwen CPU, GLiNER v1 et GLiNER2 | `experimental,cuda`; les mêmes moteurs et une capacité GPU compilée séparément |
| `anonym-core` et crate GLiNER2 (`tools/nemo-compatible/rust`) | ONNX Runtime chargé dynamiquement à partir du runtime CPU épinglé ; pas de session ni de politique CUDA compilée | Même API ORT, frontière d'enregistrement de CUDA EP derrière la feature ; garde le choix de CPU, les budgets, les replis et les optimisations existantes |
| `llama-cpp-2` | Bibliothèque CPU embarquée ; son build C++ demande toujours CMake, une chaîne C++ et libclang | L'exécutable principal conserve exactement ce runtime CPU. Seul le workspace isolé `tools/qwen-cuda-worker` active la feature `llama-cpp-2/cuda`, utilise `nvcc` et produit le worker optionnel. Pas d'unification de features avec le desktop |
| Démarrage Windows | Aucune ouverture de `nvcuda.dll`, aucune recherche de GPU, aucune vérification ni demande de pack CUDA. Un ancien choix « CUDA » est conservé dans le fichier de préférences pour une future version compatible, mais le périphérique effectif est CPU | Sonde System32 et vérification/chargement des packs précédents. Sans GPU, pilote ou mémoire compatible, le repli existant reste explicite. Qwen ne déclenche son worker que lorsque son utilisation est sélectionnée |
| Assemblage | ORT CPU, worker PDFium et notices habituelles, ni worker Qwen CUDA ni DLL NVIDIA | Même base + worker Qwen CUDA authentifié et notices correspondantes. Bibliothèques GPU provisionnées séparément par le mécanisme existant : pas de Toolkit ni de DLL CUDA dans le ZIP |
| CI | Build/test habituel `windows-experimental` garde `experimental` seul | Le workflow portable existant conserve le parcours CUDA par défaut et peut vérifier à la demande les deux variantes du paquet sur un runner sans GPU. Ce contrôle ne prétend pas qualifier un vrai GPU |

Aucun poids, seuil, label, mapping métier ou garde d'export ne change. Les
optimisations du détecteur, les tailles des fenêtres, les passes et le
repli CPU sont communs. CUDA est une capacité du **binaire**, alors que
l'option Qwen est une **préférence d'exécution** pour NeMo. Les combinaisons
CPU / CUDA × avec / sans Qwen sont donc indépendantes. Pour confirmer CUDA
réel, ne pas se fier à la compilation : utiliser les rapports des
périphériques par modèle et la qualification GPU existante.

## Windows x64 depuis WSL2

Depuis la racine du dépôt (avec les prérequis Windows de compilation déjà installés) :

```bash
LIBCLANG_PATH='C:\Program Files\LLVM\bin' WSLENV="${WSLENV:+$WSLENV:}LIBCLANG_PATH/w" \
  bash scripts/build-portable-windows-from-wsl.sh --backend cpu \
  --python-exe 'C:\Users\bertr\miniforge3\envs\py311_llm\python.exe'

LIBCLANG_PATH='C:\Program Files\LLVM\bin' WSLENV="${WSLENV:+$WSLENV:}LIBCLANG_PATH/w" \
  bash scripts/build-portable-windows-from-wsl.sh --backend cuda \
  --python-exe 'C:\Users\bertr\miniforge3\envs\py311_llm\python.exe'
```

Adapter le chemin Windows de Python s'il diffère. Sans `--backend`, la
commande choisit CPU. Chaque invocation place le ZIP dans un nouveau
`target/portable-windows/build-*`, indique sa variante, sa taille et son
SHA-256. Aucun binaire n'est publié. Le wrapper fait une copie ponctuelle
sur un lecteur Windows et appelle PowerShell natif, il ne cross-compile
pas depuis Linux. Depuis PowerShell 7.4+ Windows x64 :

```powershell
./scripts/build-portable-windows.ps1 -Backend cpu  -PythonExe (Get-Command python.exe).Source
./scripts/build-portable-windows.ps1 -Backend cuda -PythonExe (Get-Command python.exe).Source
```

Les deux builds ont besoin des outils habituels : Node 24 x64, Rust MSVC
1.95.0, Visual Studio/Build Tools avec MSVC v143 x64/x86 et Windows SDK,
CMake, Ninja, LLVM/libclang, Python Windows 3.11+ (build seulement). WSL
requiert Git, rsync et l'interopérabilité Windows. Le script CUDA récupère
les seuls outils NVIDIA **de compilation** vérifiés ; la commande CPU ne
lance jamais cet approvisionnement. À l'exécution, aucun Toolkit ou outil
de compilation n'est nécessaire ; le pilote NVIDIA ne concerne que CUDA.

## Linux : développement CPU

Sur une machine de développement Tauri Linux (WebKitGTK, GTK, C++,
CMake, libclang, Node et Rust installés) :

```bash
cd apps/desktop
npm ci
npm run build
npm run tauri -- build --features experimental --no-bundle -- --locked
```

Le backend CUDA produit reste Windows x64 ; le flag Rust peut être vérifié
sur Linux sans GPU mais ce n'est pas une qualification CUDA Linux.

## Comparaison et qualification

Les imports PE du programme principal sont contrôlés dans les deux
paquets. Le contrôle portable CPU exige également l'absence du worker et
des DLL NVIDIA dans le ZIP ; le contrôle CUDA exige le worker vérifié et
garde la vérification « le principal se charge sans NVIDIA ». Le parcours
cache vide vérifie la capacité annoncée et l'utilisation CPU réelle, avec
repli explicite uniquement pour le build CUDA sur runner sans GPU.

Pour comparer la taille et le coût de compilation Windows, garder le
même environnement et des worktrees distincts pour les paquets à froid ;
mesurer l’incrémental avec deux builds Cargo/Tauri successifs dans le même
`target` sans réassembler le ZIP. Le wrapper WSL efface sa copie temporaire. Consigner taille, imports, RAM d'un même démarrage à cache
identique et versions de la chaîne. Le gain certain de composition est
l'omission du worker CUDA et de ses notices, pas un chiffre de taille ou
de RAM tant que les deux paquets n'ont pas été mesurés sur Windows.
