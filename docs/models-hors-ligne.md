# Installer les modèles locaux de PseudoCraft

PseudoCraft ne contacte pas les dépôts de modèles au démarrage. Il contrôle les fichiers déjà présents dans le cache propre à l’utilisateur, puis les utilise localement. Un TXT ou un PDF textuel vérifié demande **GLiNER**. La lecture expérimentale des PDF numérisés demande les **deux poids OCR** ; elle ne permet pas l’export pseudonymisé. Le modèle d’**orientation automatique** est facultatif : son absence ne bloque pas la lecture et la rotation manuelle reste disponible.

## Version des noms : un clic, ou un dossier

La version des noms installe en une fois le modèle de détection (GLiNER2.5), la lecture des documents numérisés, l’orientation et les tableaux : environ 1,17 Go. Le premier démarrage et **Réglages** montrent le même bloc **Modèles** : une ligne par fonction avec son état (installé, à installer, en cours, incomplet, abîmé), et un seul bouton, **Tout installer**, **Installer ce qui manque** ou **Reprendre**. Ce bouton est le seul geste qui télécharge ; le démarrage et les réglages ne font que vérifier les fichiers présents. La place libre est indiquée et l’installation s’annule. Il n’y a ni moteur ni profil à choisir.

Les détails techniques, repliés, donnent le modèle, sa révision et le processeur. Les modèles d’une version précédente ne sont pas lus ni supprimés : leur place sur le disque y est indiquée.

Hôtes à autoriser : `huggingface.co`, `*.huggingface.co`, `*.hf.co`, `github.com` et `*.githubusercontent.com`. Seules les variables d’environnement et les certificats de Windows sont lus : **le proxy système de Windows ne l’est pas**.

La mise à jour de l’application est un autre échange, qui se coupe dans **Réglages** pour la recherche au démarrage : autorisez `api.github.com`, `github.com` et `*.githubusercontent.com`. Comme l’installation des modèles, elle lit les variables d’environnement de proxy et les certificats de Windows, mais **pas le proxy système de Windows** ; si seul ce réglage permet de sortir, mettez à jour à la main.

### Sur un poste sans réseau

Préparez, sur un ordinateur autorisé, **un seul dossier, à plat**, avec les 19 fichiers ci-dessous sous ces noms exacts, puis choisissez **Importer depuis un dossier**, sous le bouton d’installation. Chaque fichier est vérifié par sa taille et son empreinte. Un pack incomplet ou modifié n’est pas installé.

Les 15 fichiers du modèle de détection viennent du dépôt [XB82/gliner2.5-multi-onnx-fp32](https://huggingface.co/XB82/gliner2.5-multi-onnx-fp32/tree/91d4c68798622f719ef028f72fc00313f182741d), à cette révision exacte :

| Fichier | Octets | SHA-256 |
| --- | ---: | --- |
| `LICENSE` | 11358 | `cfc7749b96f63bd31c3c42b5c471bf756814053e847c10f3eb003417bc523d30` |
| `LICENSE.mDeBERTa` | 1141 | `c2cfccb812fe482101a8f04597dfc5a9991a6b2748266c47ac91b6a5aae15383` |
| `NOTICE` | 1407 | `8abb09a5f2d628f292d84f5a0ba7ade1b90d1a874679d59199ce38ed29c639dc` |
| `README.md` | 1734 | `b5dc51c8d4615b8a0fda49d9e67069d383ab63dcdf4e76c9f6fa5a7d36221555` |
| `boundary_head_L128_fp32.onnx` | 64861 | `7b308a0cc1b8cae37d91ecd7cfbc162de0cd7b87d1c4f366b30589898ccc26aa` |
| `boundary_head_L128_fp32.onnx.data` | 5739290 | `ee5e988ab875ae9ad827aa06a5c7348ddac3f98e3ce1321bf56709d5a4377b22` |
| `boundary_head_L256_fp32.onnx` | 64907 | `abfe1832c5ff2ee5db85f9414ab67f36d837136dbdddb49a2c2c0cb37f8beb69` |
| `boundary_head_L256_fp32.onnx.data` | 7418138 | `252d6be6d4ce8e7f74c3a7848b7f24a472bf42142911ead998f8bc503bb2550c` |
| `boundary_head_L64_fp32.onnx` | 63955 | `796ec2c0d8a451afedac623bad6e5864f567a0093d57e9e56dbecb591b5efa11` |
| `boundary_head_L64_fp32.onnx.data` | 5061900 | `a4007ba257c99ad3067f13ddb05a95d9f3738fc95760a3d186fc8d0efc26a239` |
| `boundary_manifest.json` | 746 | `77c2c10e52ad7fcd146320409271452a6aae35b537a16bcf1c25b43cdc34523a` |
| `encoder_fp32.onnx` | 1111055955 | `660df81d871783e1256a74a4efbd8e6e157f164494d2d0f40297f5617e456aee` |
| `pseudocraft-base.json` | 2094 | `9d502313c11c1174624ff78db0a04dc4eb786644fe5188adea7fce4874a29fe2` |
| `routed_gather_fp32.onnx` | 2735 | `bf28bd6cfce26840c2978557603ef289159f9091d1a4edd7d5b9084b363eb5ad` |
| `tokenizer.json` | 16035853 | `c62446df87ae18ec98b133f8f84fc449a07cc89bbf8ef192a4cb5f9c53777a7a` |

Les quatre fichiers de lecture viennent des releases [models-ocr-v1](https://github.com/XavBertrand/pseudocraft/releases/tag/models-ocr-v1) et, pour `slanet-plus.onnx`, [models-slanet-plus-v1](https://github.com/XavBertrand/pseudocraft/releases/tag/models-slanet-plus-v1) :

| Fichier | Octets | SHA-256 |
| --- | ---: | --- |
| `text-detection.onnx` | 2499479 | `a917b23dbd9524b465df7e922641b3ff2981623df4ded5a0234004ef2fee7cfe` |
| `latin_PP-OCRv5_rec_mobile.onnx` | 7904513 | `b20bd37c168a570f583afbc8cd7925603890efbcdc000a59e22c269d160b5f5a` |
| `PP-LCNet_x1_0_doc_ori.onnx` | 6788069 | `af9a0a4f317ff0709ce752067807f819cb15d883f8ecad89f28df1c6ee2d9c92` |
| `slanet-plus.onnx` | 7782138 | `7790c0c13ce064782c9d22ebeb16b4da8216f83d3ba576da962c106ef58386da` |

## Autres versions : modèle par modèle

### Sur l’ordinateur qui exécutera PseudoCraft

1. Dans **Options → Modèles locaux**, choisissez **Télécharger** pour le modèle voulu ou **Importer un pack local**.
2. En import local, sélectionnez **l’archive ZIP GLiNER intacte**, **le dossier contenant les deux fichiers OCR nommés ci-dessous**, ou **le fichier ONNX officiel d’orientation**. Ce sont trois choix indépendants. Pour l’orientation, le nom source `inference.onnx` est également accepté.
3. Vérifiez que le modèle choisi est indiqué **Installé**, puis déconnectez le réseau si vous souhaitez tester l’utilisation hors ligne. Fermez puis rouvrez un aperçu OCR déjà ouvert si vous venez d’ajouter l’orientation.

Les poids sont téléchargés depuis les releases GitHub de PseudoCraft (y compris les redirections vers le CDN GitHub), uniquement après action. Aucun repli vers Hugging Face, ModelScope ou le bucket S3 d’Ocrs. Si l’accès à GitHub est interdit sur un poste professionnel, demandez à votre équipe informatique d’approuver le transfert des seuls fichiers de modèles. Ne désactivez pas ses protections. Aucun fichier de dossier, PDF ou dictionnaire de PseudoCraft n’est à transférer.

### Préparer les fichiers sur un ordinateur autorisé

Téléchargez seulement ce dont vous avez besoin. Vous pouvez utiliser les liens ci-dessous ou, **sur l’ordinateur de préparation seulement**, Python 3.11+ :

```powershell
py -3 tools/m3b/prepare-offline-models.py C:\Temp\pseudocraft-modeles gliner ocr orientation
```

Le script ne téléverse rien, contrôle la taille et la somme SHA-256, et laisse un fichier par source dans `gliner/`, `ocr/` ou `orientation/`. Il ne crée ni miroir public ni archive supplémentaire. L’application refait les vérifications à l’import, indépendamment du script. N’ajoutez pas les poids au dépôt, aux pièces de PR ou aux distributions ZIP/Setup de l’application.

| Modèle | Fichier à importer | Octets | SHA-256 |
| --- | --- | ---: | --- |
| GLiNER M2 | [pseudocraft-gliner-m2-1fcf13e-aaa003a.zip](https://github.com/XavBertrand/pseudocraft/releases/download/model-m2-1fcf13e-aaa003a/pseudocraft-gliner-m2-1fcf13e-aaa003a.zip) | 1173164465 | `2618396819aecab4f8b9735bb7734455a40539f4e970632ced7634771eb43182` |
| Détection OCRS | [text-detection.onnx](https://github.com/XavBertrand/pseudocraft/releases/download/models-ocr-v1/text-detection.onnx) | 2499479 | `a917b23dbd9524b465df7e922641b3ff2981623df4ded5a0234004ef2fee7cfe` |
| Reconnaissance OCR v5 Latin | [latin_PP-OCRv5_rec_mobile.onnx](https://github.com/XavBertrand/pseudocraft/releases/download/models-ocr-v1/latin_PP-OCRv5_rec_mobile.onnx) | 7904513 | `b20bd37c168a570f583afbc8cd7925603890efbcdc000a59e22c269d160b5f5a` |
| Orientation PP-LCNet | [PP-LCNet_x1_0_doc_ori.onnx](https://github.com/XavBertrand/pseudocraft/releases/download/models-ocr-v1/PP-LCNet_x1_0_doc_ori.onnx) | 6788069 | `af9a0a4f317ff0709ce752067807f819cb15d883f8ecad89f28df1c6ee2d9c92` |

Ne renommez pas les deux fichiers de la ligne OCRS et de la ligne OCR v5 Latin dans le dossier `ocr/`. Une archive GLiNER extraite, un ONNX quelconque, d’autres versions ou une archive reconstituée ne constituent pas des packs acceptés. Prévoyez plusieurs Gio libres pour l’installation de GLiNER, car le ZIP et les fichiers vérifiés sont préparés temporairement avant publication.

- **Non installé ou à vérifier** : installez ce modèle sans attendre les autres.
- **Téléchargement impossible** : passez par l’import local et le transfert approuvé.
- **Modèle non vérifiable** (`model_invalid` ou `ocr_model_invalid`) : comparez la taille et le SHA-256, puis réessayez avec les fichiers exacts ; aucune donnée d’un pack mal vérifié n’est publiée.
- **Cache inaccessible** (`model_cache` ou `ocr_model_cache`) : vérifiez les droits du compte courant et l’espace disque. Décompressez l’application complète si le message signale plutôt l’absence du runtime.

### Provenance et redistribution

- Le [pack GLiNER M2](https://github.com/XavBertrand/pseudocraft/releases/tag/model-m2-1fcf13e-aaa003a) contient ses notices. Le [modèle GLiNER épinglé](https://huggingface.co/urchade/gliner_multi_pii-v1/tree/1fcf13e85f4eef5394e1fcd406cf2ca9ea82351d) est référencé Apache-2.0 et le [modèle de base mDeBERTa](https://huggingface.co/microsoft/mdeberta-v3-base/tree/a0484667b22365f84929a935b5e50a51f71f159d) MIT dans les sources du pack.
- La [release des modèles OCR et orientation](https://github.com/XavBertrand/pseudocraft/releases/tag/models-ocr-v1) contient les trois ONNX exacts, leur manifeste et leurs notices. Le détecteur OCRS issu de S3 est sous **CC BY-SA 4.0**. La licence publiée par le mainteneur couvre les poids pré-entraînés et son script permet d’identifier l’export S3 ; l’empreinte reste celle de cet export, pas celle du détecteur plus récent sur Hugging Face.
- L’export RapidOCR Latin v5 et l’ONNX PP-LCNet de PaddlePaddle sont sous **Apache-2.0**. Le [manifeste](../tools/m3b/ocr-model-release.json) relie chaque fichier à sa source et à la preuve de licence ; les [notices](../tools/m3b/licenses/OCR-MODEL-NOTICE.md) donnent les attributions. Les binaires ne sont ni dans l’historique Git, ni dans le ZIP ou le Setup de l’application.
