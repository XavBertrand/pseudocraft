# C11 local expérimental, FP32 CPU

C11 désigne le meilleur adaptateur du criblage `g25-C11` (GLiNER2.5 Multi boundary, rang 4, graine 42), et non le modèle de base ou le dernier checkpoint trouvé par ordre lexical. Le kit d’origine et la révision du checkpoint sont vérifiés. Les poids, les références et les journaux de l’export ne sont jamais publiés. Aucun accès aux corpus.

Depuis le dépôt, avec l’environnement WSL `~/dataset2/ft-env-g25` et les dépendances ONNX d’export disponibles :

```bash
bash tools/nemo-compatible/c11/export-wsl.sh --install-export-deps
```

Le drapeau installe seulement les deux dépendances d’export épinglées par empreinte, sans toucher à Torch, au modèle ou au corpus. Sans le drapeau, le script requiert qu’elles soient déjà installées. Il compile le seul témoin Rust, fusionne hors ligne l’adaptateur dans un fichier temporaire, exporte en FP32 et compare le décodage ONNX à PyTorch sur des textes fictifs. L’installation dans `%USERPROFILE%\.pseudocraft\models\gliner25-c11\v1` est effectuée seulement après la réussite de la parité et refuse un écrasement.

Dans le build Windows S2 : Options → Modèles locaux → Profil S2 n°2 expérimental → Modèle de détection. N0 reste le défaut. C11 est local uniquement. Une erreur C11 ne déclenche jamais une analyse N0 à sa place. Réanalysez un nouveau dossier de test pour comparer les moteurs. L’export modèle sur témoins ne constitue pas une qualification produit.

Le code d’export boundary `export_boundary_v1.py` est celui de [gliner25-rs, 580c57b](https://github.com/dariofinardi/gliner25-rs/blob/580c57b2a33e1f70a72204db82ef95a44707ec3a/onnx_conversion_scripts/export_boundary_v1.py), Apache-2.0. Il ne contient aucun poids. Voir `LICENSE.exporter` et `NOTICE.exporter`.

Pour reproduire uniquement la vérification d’ABI Rust sur de petits graphes artificiels : `test_synthetic_ort.py --runner … --ort …`. Ce test ne prouve aucune performance de C11.
