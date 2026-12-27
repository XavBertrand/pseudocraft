<p align="center">
  <img src="apps/desktop/src/assets/icone.svg" alt="Icône PseudoCraft" width="120">
</p>

# PseudoCraft

## PseudoCraft en 2 minutes

Les documents juridiques contiennent souvent des noms, coordonnées et autres informations confidentielles. Avant de transmettre leur texte à une IA, PseudoCraft vous aide à remplacer ces données par des pseudonymes cohérents, puis à retrouver les valeurs d’origine dans la réponse.

PseudoCraft est une application Windows qui traite les documents localement. Vous gardez la main sur la revue des données détectées et sur le partage du texte pseudonymisé. Les correspondances nécessaires à la restauration sont conservées sur votre ordinateur et protégées par Windows.

<!-- À insérer : GIF ou vidéo de présentation de PseudoCraft. -->

### 1. Télécharger et lancer l’application

1. Ouvrez la [page des releases PseudoCraft](https://github.com/XavBertrand/pseudocraft/releases).
2. Lorsqu’une version Windows sera publiée, téléchargez son archive ZIP et extrayez **tout son contenu** dans un dossier local.
3. Lancez l’exécutable PseudoCraft depuis ce dossier. Le programme cible Windows 11 64 bits ; consultez les notes de la release pour ses éventuels prérequis et instructions.
4. Si l’application vous le propose, installez explicitement les modèles nécessaires. Une connexion peut être requise pour cette étape ; les modèles vérifiés sont ensuite réutilisés hors ligne.

<!-- À insérer : capture du lancement et de l’installation des modèles. -->

### 2. Pseudonymiser un document

1. Ouvrez ou créez un dossier de travail, puis importez votre document.
2. PseudoCraft extrait le texte et propose les données à pseudonymiser. Pour les pages numérisées prises en charge, une reconnaissance locale du texte (OCR) peut intervenir.
3. Vérifiez les propositions, traitez les éventuelles ambiguïtés et contrôlez l’aperçu. Les pseudonymes sont attribués de manière cohérente au sein du dossier.
4. Exportez le résultat, puis relisez-le avant de le partager avec une IA ou un autre destinataire. Le document original est conservé.

<!-- À insérer : capture de l’import et de la revue. -->
<!-- À insérer : capture de l’aperçu et de l’export. -->

Le parcours prend en charge les fichiers texte TXT. Les travaux sur les PDF et les documents Word DOCX sont en cours d’intégration : leur disponibilité et les types de documents acceptés dépendront de la version publiée. Les mises en page, images et structures complexes ne sont pas nécessairement conservées ou prises en charge.

### 3. Restaurer une réponse d’IA

Copiez le texte pseudonymisé dans l’outil d’IA de votre choix. Une fois la réponse obtenue, revenez dans PseudoCraft, sélectionnez le dossier correspondant au document, puis collez la réponse dans l’espace de restauration. L’application utilise les correspondances locales pour remplacer les pseudonymes reconnus par leurs valeurs d’origine. Vérifiez le texte restauré avant de l’utiliser ou de le partager.

La restauration dépend des correspondances du dossier et des pseudonymes effectivement présents dans la réponse : une IA peut les modifier ou en inventer, auquel cas ils peuvent ne pas être reconnus. Conservez l’accès à votre compte Windows et à vos données locales pour retrouver vos correspondances.

<!-- À insérer : capture du collage de la réponse et de sa restauration. -->

### Le parcours en un schéma

```mermaid
flowchart TD
    A[Document local] --> B[Extraction du texte et OCR si nécessaire]
    B --> C[Détection des données sensibles]
    C --> D[Revue par l’utilisateur]
    D --> E[Pseudonymes cohérents]
    E --> F[Contrôles et export]
    E --> G[Correspondances locales protégées]
    F --> H[Envoi du texte pseudonymisé à une IA]
    H --> I[Collage de la réponse dans PseudoCraft]
    I --> J[Restitution des valeurs d’origine]
    G --> J
```

## Téléchargement

Les exécutables et les instructions propres à chaque version seront disponibles sur la [page des releases](https://github.com/XavBertrand/pseudocraft/releases). La distribution prévue est une archive ZIP à extraire, contenant l’exécutable et les fichiers nécessaires à son fonctionnement. Consultez les notes de la version pour connaître les formats disponibles et les prérequis.

## Limites et confidentialité

La détection automatique peut manquer des informations personnelles, et l’OCR peut commettre des erreurs. **Une revue humaine reste nécessaire avant tout partage.** Les contrôles techniques vérifient le traitement et l’export, mais ne garantissent pas l’absence de données sensibles. Les documents hors des profils acceptés ou les opérations dont les ressources ou contrôles obligatoires échouent sont refusés.

L’application fonctionne localement sur CPU, sans serveur applicatif ni télémétrie. Les modèles sont vérifiés et réutilisés hors ligne après installation ; leur téléchargement n’a lieu qu’à la suite d’une action explicite. Le texte envoyé à une IA extérieure est ensuite soumis aux conditions et aux pratiques de ce service.

## Licences

Le code propre à PseudoCraft ne dispose pas actuellement d’une licence accordant des droits d’utilisation ou de redistribution : son accès public ne constitue pas une licence open source. Voir le fichier [LICENSE](LICENSE). Les composants et modèles tiers conservent leurs licences respectives ; leurs notices et leur provenance sont détaillées dans l’[audit des licences](docs/model-license-audit.md).

## Développer et contribuer

Le moteur est écrit en Rust ; l’interface utilise Tauri, React, TypeScript et Vite. Pour construire le ZIP portable Windows x64, la procédure documentée utilise WSL sur un hôte Windows avec notamment Rust 1.95.0, Node.js 24, les outils MSVC et le SDK Windows, PowerShell, LLVM, Ninja et Python 3.11+ pour certaines étapes de construction. Python n’est pas requis pour utiliser l’application produite.

Depuis la racine du dépôt, après installation des prérequis décrits dans le [guide de développement](docs/development.md#construire-le-zip-portable-windows-x64-depuis-wsl) :

```bash
./scripts/build-portable-windows-from-wsl.sh --backend cpu
```

Le script produit un ZIP de développement sous `target/portable-windows/`. Le guide précise notamment la configuration de LLVM, les dépendances natives et les vérifications Windows. Les contributions sont à préparer sur une branche issue de `develop`, puis à proposer par pull request vers `develop`. Utilisez des données synthétiques pour les tests et consultez les [instructions de développement](docs/development.md) et les [exigences de sécurité](docs/security.md).
