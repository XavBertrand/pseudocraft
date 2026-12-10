# CUDA / Windows x64 — preuves amont, pas une autorisation de publier

Archives exactes lues et vérifiées intégralement : ONNX Runtime GPU Windows x64
1.24.3 (variante CUDA 12), CUDA Toolkit 12.8.1 pour cuDART, cuBLAS et cuFFT,
et cuDNN 9.10.2.21 CUDA 12. Les tailles/SHA-256 des DLL sélectionnées et de
leurs licences d'origine sont dans `cuda-upstream-win-x64-audit.json`.
Aucune DLL TensorRT n'est nécessaire dans cette sélection. Aucune DLL
n'a été publiée ni intégrée au registre des packs de l'application.

Le relevé PE statique prouve les imports directs : cuBLAS, cuBLASLt, cuDART,
cuDNN, cuFFT et le provider partagé calculé sur le même lot ORT, outre les
bibliothèques système et CRT de Microsoft. Cela **ne prouve pas** la fermeture
des dépendances chargées tardivement par cuDNN, l'ancienneté minimale du
driver, ni le démarrage de CUDA. Mesurer les DLL effectivement chargées
et les opérateurs CUDA sur Windows natif avant de figer ces versions.
Le worker Qwen n'est pas compris : compiler avec les bindings épinglés,
inventorier l'exécutable et ses imports PE/librairies différées à part.

Les 15 DLL totalisent 2 362 350 000 octets avant compression. Une archive
stockée en un seul fichier dépasse la limite de 2 Gio par actif GitHub.
Préférer une archive déterministe compressée, ou plusieurs actifs épinglés
avec publication *atomique du dossier complet* après vérification ; ne pas
rendre les DLL disponibles individuellement au runtime.

Les licences incluses dans les archives CUDA et cuDNN listent des portions
redistribuables sous conditions : utilisation par l'application, fonctionnalité
propre, mentions et conditions de redistribution, et autres obligations du
texte exact. Elles ne suffisent pas à établir qu'un ZIP de DLL autonomes
accessible publiquement sous une release séparée satisfait ces conditions.
Tant que le mode de distribution n'est pas vérifié, garder le registre
vide. Ne pas redistribuer le toolkit, les pilotes, le CRT Microsoft ou
les fichiers non inventoriés. Vérifier également l'usage des outils
Visual Studio/MSVC avant publication d'un worker Windows.

## Reproduire sur des fichiers officiels séparés

Chaque URL publique et les taille/empreinte attendues par archive figurent
dans `cuda-upstream-win-x64.json`. Enregistrer les fichiers avec les noms
du manifeste dans un répertoire dédié, puis exécuter :

```sh
python3 tools/m8/audit-cuda-supply.py --inputs /chemin/aux/archives --out /chemin/rapport.json
```

Dépendance du diagnostic : GNU objdump avec support PE x64. Il ne lance
aucune DLL, n'écrit qu'un rapport, ne télécharge rien et n'installe rien.
Comparer à l'inventaire reproduit, qui ne contient aucun binaire.

Sources : [Microsoft ORT 1.24.3](https://github.com/microsoft/onnxruntime/releases/tag/v1.24.3),
[NVIDIA CUDA 12.8.1](https://developer.download.nvidia.com/compute/cuda/redist/redistrib_12.8.1.json),
[NVIDIA cuDNN 9.10.2](https://developer.download.nvidia.com/compute/cudnn/redist/redistrib_9.10.2.json),
[limite GitHub Releases](https://docs.github.com/en/repositories/releasing-projects-on-github/about-releases).
