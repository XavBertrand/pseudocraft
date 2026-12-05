# Installer les modèles locaux de PseudoCraft

PseudoCraft ne contacte pas les dépôts de modèles au démarrage. Il contrôle les fichiers déjà présents dans le cache propre à l’utilisateur, puis les utilise localement. Un TXT ou un PDF textuel vérifié demande **GLiNER**. La lecture expérimentale des PDF numérisés demande les **deux poids OCR** ; elle ne permet pas l’export pseudonymisé. Le modèle d’**orientation automatique** est facultatif : son absence ne bloque pas la lecture et la rotation manuelle reste disponible.

## Sur l’ordinateur qui exécutera PseudoCraft

1. Dans **Options → Modèles locaux**, choisissez **Télécharger** pour le modèle voulu ou **Importer un pack local**.
2. En import local, sélectionnez **l’archive ZIP GLiNER intacte**, **le dossier contenant les deux fichiers OCR nommés ci-dessous**, ou **le fichier ONNX officiel d’orientation**. Ce sont trois choix indépendants. Pour l’orientation, le nom source `inference.onnx` est également accepté.
3. Vérifiez que le modèle choisi est indiqué **Installé**, puis déconnectez le réseau si vous souhaitez tester l’utilisation hors ligne. Fermez puis rouvrez un aperçu OCR déjà ouvert si vous venez d’ajouter l’orientation.

Les poids sont téléchargés depuis les releases GitHub de PseudoCraft (y compris les redirections vers le CDN GitHub), uniquement après action. Aucun repli vers Hugging Face, ModelScope ou le bucket S3 d’Ocrs. Si l’accès à GitHub est interdit sur un poste professionnel, demandez à votre équipe informatique d’approuver le transfert des seuls fichiers de modèles. Ne désactivez pas ses protections. Aucun fichier de dossier, PDF ou dictionnaire de PseudoCraft n’est à transférer.

## Préparer les fichiers sur un ordinateur autorisé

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
