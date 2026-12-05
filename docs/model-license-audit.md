# Audit des licences des modèles distribués

**4 décembre 2026.** Périmètre : la PR #18 au commit `6b8d26f` et les deux
releases de modèles. Contrôle documentaire et technique des fichiers distribués,
pas un avis juridique ni un audit de tous les exécutables et dépendances tiers.

## Conclusion

Les licences et notices essentielles sont livrées avec les modèles examinés.
Aucune restriction supplémentaire imposée aux destinataires par PseudoCraft
n’a été relevée. La lacune principale concernait le **code de PseudoCraft** :
aucun fichier LICENSE racine ni aucune déclaration de licence du code propre
n’a été trouvé. Le fichier racine ajouté et le README expliquent cette situation
sans choisir de licence ni accorder de droits. Il reste à l’ayant droit à choisir
une licence s’il souhaite distribuer ce code en open source. C’est distinct des
permissions déjà accordées pour les modèles tiers.

## Inventaire et preuves

| Fichier ou pack | Licence | Source et notices |
| --- | --- | --- |
| `text-detection.onnx`, export S3 d’Ocrs inchangé | CC BY-SA 4.0 | [Release OCR](https://github.com/XavBertrand/pseudocraft/releases/tag/models-ocr-v1) : notice, URL source exacte et empreinte dans le [manifeste](../tools/m3b/ocr-model-release.json). [Licence des poids publiée par le mainteneur](https://github.com/robertknight/ocrs-models/blob/11352e8/LICENSE.md#pre-trained-models) et [script amont identifiant le fichier S3](https://github.com/robertknight/ocrs/blob/7740d75/ocrs/examples/download-models.sh). |
| `latin_PP-OCRv5_rec_mobile.onnx`, RapidOCR v3.10.0 | Apache-2.0 | [Registre v3.10.0](https://github.com/RapidAI/RapidOCR/blob/v3.10.0/python/rapidocr/default_models.yaml) : URL et SHA-256 de l’export. [Notice RapidOCR](https://github.com/RapidAI/RapidOCR/blob/14d12ff9cc7f7c8354871e49811bd9fbde4860b0/python/MODEL_LICENSES.md) : les poids amont relèvent de Baidu et/ou des ayants droit PaddleOCR ; RapidAI/RapidOCR a réalisé et distribué la conversion ONNX. |
| `PP-LCNet_x1_0_doc_ori.onnx` | Apache-2.0 | [Fiche PaddlePaddle épinglée](https://huggingface.co/PaddlePaddle/PP-LCNet_x1_0_doc_ori_onnx/tree/7330ab7039123e46af2dc03154b9969aa412c61d). Fichier officiel `inference.onnx` renommé, octets inchangés. |
| Pack GLiNER M2 avec éléments mDeBERTa-v3-base | Apache-2.0 pour l’export GLiNER ; MIT pour les éléments mDeBERTa | [GLiNER amont](https://huggingface.co/urchade/gliner_multi_pii-v1/tree/1fcf13e85f4eef5394e1fcd406cf2ca9ea82351d), [mDeBERTa amont](https://huggingface.co/microsoft/mdeberta-v3-base/tree/a0484667b22365f84929a935b5e50a51f71f159d), [pack public](https://github.com/XavBertrand/pseudocraft/releases/tag/model-m2-1fcf13e-aaa003a). Le modèle de base n’est pas livré comme un second checkpoint indépendant ; les éléments amont utilisés par l’export restent crédités. |

Contrôles effectués : téléchargement anonyme des trois documents de la release
OCR (`Apache-2.0.txt`, `OCR-MODEL-NOTICE.md`, `ocr-model-release.json`),
comparés octet pour octet aux fichiers de référence du dépôt. Les empreintes
des trois binaires correspondent à la vérification de publication. Les trois
notices internes GLiNER ont été lues directement dans le ZIP public par requête
HTTP partielle (206), puis comparées au dépôt après normalisation des fins de
ligne prévue par le script de fabrication. Le ZIP complet de 1 173 164 465
octets n’a pas été retéléchargé ni réhaché pour cet audit.

## CC BY-SA 4.0 : contrôle des sections 2 et 3

- **§2(a)(1) et (4), portée.** Redistribution du même fichier ONNX au titre
  de la licence du mainteneur, sans modification ni conversion de PseudoCraft.
  Le modèle est un asset autonome ; la publication ne prétend pas sous-licencier
  l’œuvre ni conférer de droits de marque ou de brevet.
- **§2(a)(5), destinataires.** Le droit arrive directement de l’offrant de la
  licence. Le fichier est téléchargeable anonymement et en clair au sens de
  l’absence de DRM, via HTTPS. Pas de licence d’utilisation à accepter pour
  obtenir les poids, ni de restriction supplémentaire de copie ou
  redistribution identifiée. L’usage commercial n’est pas exclu par BY-SA.
- **§3(a), attribution.** La notice publiée donne le projet Ocrs et Robert
  Knight, crédite HierText et Google Research, identifie la licence et renvoie
  à son texte et à l’exclusion de garantie du §5. Le manifeste donne l’URL
  directe et l’empreinte. La notice déclare l’absence de modification par
  PseudoCraft. Aucun autre avis de copyright ou de modification antérieure
  fourni spécifiquement avec cet export n’a été identifié. Il faut conserver
  les mentions fournies, y compris les avis de modifications antérieures si
  applicables, et traiter toute demande de retrait d’attribution prévue par
  le §3(a)(3) dans la mesure du raisonnablement possible.
- **§3(b), partage à l’identique.** Aucun fichier adapté n’est distribué par
  PseudoCraft ; le binaire redistribué reste sous sa licence d’origine. Toute
  adaptation du modèle qui serait partagée doit respecter le §3(b), notamment
  la licence compatible requise, sa mention et l’absence de restrictions
  supplémentaires. Le chargement à l’exécution d’un fichier séparé n’est pas
  présenté comme une adaptation du modèle par l’application.

[Texte juridique CC BY-SA 4.0](https://creativecommons.org/licenses/by-sa/4.0/legalcode.en).

## Apache-2.0 et MIT : redistribution

- **Apache §4(a)** : copie intégrale dans `Apache-2.0.txt` pour la release
  OCR et dans `licenses/GLiNER-Apache-2.0.txt` pour GLiNER. Les exclusions
  de garantie et de responsabilité figurent dans les §§7 et 8 du texte livré.
- **§4(b)** : Latin est crédité à RapidOCR pour l’export ; le fichier servi
  est inchangé par PseudoCraft. PP-LCNet n’a changé que de nom, ce que la
  notice dit. Dans le ZIP GLiNER, `licenses/MODEL-NOTICE.txt` signale
  explicitement la conversion du checkpoint en graphe ONNX CPU FP32 opset 19,
  l’adaptation du tokenizer et la génération des configurations. Ces avis
  sont distincts des poids ; ne pas redistribuer un export isolé sans ses
  notices applicables.
- **§4(c) et (d)** : conserver les mentions pertinentes d’origine et le contenu
  applicable d’un éventuel NOTICE amont. Pour Latin, la notice publique
  attribue le modèle à PaddlePaddle/PaddleOCR et l’export à RapidAI/RapidOCR
  et pointe vers la notice détaillée qui identifie les ayants droit, précisés
  aussi dans l’inventaire ci-dessus. RapidOCR n’a pas identifié de NOTICE
  distinct applicable à ses modèles enregistrés. Aucun NOTICE distinct n’a
  été identifié dans les révisions amont de GLiNER ou de PP-LCNet examinées.
  Les notices internes et la documentation n’impliquent aucune approbation
  par leurs auteurs et n’ajoutent aucune clause aux licences.
- **MIT** : `licenses/DeBERTa-MIT.txt` contient le copyright Microsoft
  Corporation, la permission et les exclusions de garantie et de
  responsabilité. Ces mentions doivent accompagner les copies concernées.

[Texte Apache-2.0](https://www.apache.org/licenses/LICENSE-2.0) ·
[Notices OCR livrées](https://github.com/XavBertrand/pseudocraft/releases/download/models-ocr-v1/OCR-MODEL-NOTICE.md) ·
[Notice interne GLiNER](../tools/m3b/licenses/MODEL-NOTICE.txt).

## Séparation des distributions et droits des destinataires

Les poids ne sont ni intégrés aux binaires de PseudoCraft, ni livrés dans le ZIP
portable ou le Setup du candidat, ni enregistrés dans Git. Ils sont des assets
GitHub Releases téléchargeables séparément. PseudoCraft les provisionne sur
demande ou par import local, dans le cache propre à l’utilisateur ; il n’en
télécharge aucun au démarrage. Il charge ensuite les modèles depuis ce cache.
Les empreintes et tailles épinglées sont une condition de prise en charge par
l’application, pas une interdiction de modifier, copier ou redistribuer un
modèle en dehors de celle-ci en respectant sa licence. Pas de DRM ni de
restriction additionnelle de PseudoCraft repérée dans les releases publiques,
le guide, les paramètres d’installation et le code de provisionnement examinés.

Références techniques : [guide hors ligne](models-hors-ligne.md),
[cache OCR](../crates/anonym-service/src/ocr_preview/cache.rs),
[commandes des modèles](../apps/desktop/src-tauri/src/experimental/model_commands.rs),
[assemblage Windows](../tools/m3b/assemble-experimental.ps1).
Rejouer les contrôles si un binaire, une provenance, un package, une notice
amont ou les conditions de distribution changent.
