# M8 CUDA · qualification séparée

Base gelée : `d0d1128773f6e8f8126430f6b22595c4b4275bd2`.
Le benchmark A/B/C reste sur sa propre branche et n'utilise jamais cette
configuration. Aucun changement de modèle, d'annotation, de seuil ou de garde.

## Sélection du périphérique

Un réglage « Automatique » ou « CPU uniquement » est lu au démarrage. CPU
forcé ne charge pas le pilote. Sur Windows x64, la sonde ouvre seulement
`nvcuda.dll` depuis System32, vérifie l'initialisation et la version de l'API
pilote, énumère les périphériques et mesure leur mémoire au moment de la
sélection. Elle ne modifie ni le PATH ni l'installation système. Cette mesure
n'est pas une réservation et ne garantit ni que les bibliothèques nécessaires
soient présentes, ni qu'une session utilise effectivement CUDA.

La demande, le backend après initialisation/exécution et la raison d'un
repli sont distincts. Metal (llama.cpp) et CoreML (ONNX) ont des capacités
distinctes dans le contrat portable ; aucun portage macOS n'est inclus.

## Actifs de qualification et droits de distribution

- ONNX Runtime : conserver le lot CPU actuel. La variante officielle
  [1.24.3 Windows x64 CUDA 12](https://github.com/microsoft/onnxruntime/releases/tag/v1.24.3)
  est disponible : `onnxruntime-win-x64-gpu-1.24.3.zip`, 311219580 octets,
  SHA-256 `f2af33fea71f477027961b8027e7496ab01c6b962ae4f596bf8163192b03b326`
  (métadonnées GitHub amont ; pas une attestation des DLL effectivement chargées).
  Les DLL ORT et ses deux providers doivent provenir du même lot. Vérifier les
  licences et `ThirdPartyNotices` de la distribution choisie.
- [EP CUDA ORT](https://onnxruntime.ai/docs/execution-providers/CUDA-ExecutionProvider.html) :
  ce lot exige CUDA 12.8 ou plus récent dans la famille 12, et cuDNN majeur 9.
  Il faut épingler l'inventaire exact des imports directs et transitifs, y
  compris les bibliothèques cuDNN que l'EP charge lors du premier calcul.
- [Licence CUDA](https://docs.nvidia.com/cuda/archive/12.9.0/eula/index.html)
  et [licence cuDNN](https://docs.nvidia.com/cudnn/latest/reference/eula/) :
  seuls les fichiers redistribuables identifiés par la version applicable,
  sous leurs conditions et avec leurs notices, peuvent être empaquetés. Le
  pilote n'est pas redistribué. Les conditions portent sur la distribution
  de l'application et ne justifient pas de republier les archives SDK en bloc.
- Qwen conserve l'unique GGUF du cache M8. Avec les bindings actuels,
  `dynamic-backends` impose aussi le lien dynamique llama/ggml pour le
  binaire CPU. La séparation du binaire auxiliaire permet au logiciel CPU
  de conserver ses liens et sa distribution sans DLL NVIDIA. Le chargement
  générique de tout un répertoire GGML n'est pas un mécanisme d'intégrité.

Aucun pack GPU n'est publié sur la base de cette note. Avant activation,
vérifier le graphe PE réel, épingler chaque taille et SHA-256 ainsi que le
tag et les notices. Ne charger que le pack vérifié, n'utiliser ni DLL
trouvée dans le dossier courant ni runtime global non épinglé, et garder
l'opt-out global de téléchargement. Les poids restent dans le cache
existant sans copie pour le GPU.

## Qualification

Le passage sans GPU doit couvrir le véritable démarrage et le moteur CPU,
sans DLL CUDA ou cuDNN. Le passage RTX doit prouver l'exécution GPU
effective, et pas seulement l'installation des fichiers ou l'enregistrement
d'un provider. Une partition ONNX mixte CPU/CUDA est possible.
Comparer les mêmes entrées synthétiques de développement, distinguer les
propositions et les protections du texte écrit. Échouer sur toute nouvelle
fuite critique ou restauration non exacte. Les erreurs d'initialisation,
de requête, le manque de mémoire et l'annulation sont distincts.
