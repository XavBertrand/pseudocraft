<p align="center">
  <img src="apps/desktop/src/assets/icone.svg" alt="Icône PseudoCraft" width="120">
</p>

# PseudoCraft

## PseudoCraft en 2 minutes

Les documents juridiques contiennent des noms, des coordonnées et d’autres informations confidentielles. Avant de confier leur texte à une IA, PseudoCraft les remplace par des noms de remplacement, puis remet les vrais dans la réponse. L’application Windows fait ce travail sur votre ordinateur.

**Relisez toujours la copie avant de la partager : PseudoCraft peut laisser passer un nom.**

### Télécharger et lancer

1. Ouvrez la [page des releases](https://github.com/XavBertrand/pseudocraft/releases) et téléchargez le ZIP Windows x64.
2. Extrayez **tout son contenu**, puis ouvrez `PseudoCraft.exe`. Le programme n’est pas signé : le fichier `LISEZ-MOI.txt` du ZIP explique l’avertissement de Windows et la vérification de l’empreinte.
3. Au premier démarrage, cliquez sur **Tout installer** : environ 2 Go de modèles, téléchargés une seule fois puis utilisés hors ligne.

Il faut Windows 11 64 bits, le runtime Visual C++ x64 et WebView2.

### Mettre à jour

Quand une version plus récente est annoncée, cliquez sur **Mettre à jour**, fermez PseudoCraft puis relancez-le. Le dossier de PseudoCraft doit être modifiable. Depuis la version 0.1.0, faites une fois la mise à jour à la main : le `LISEZ-MOI.txt` du ZIP l’explique.

### Les trois étapes

1. **Anonymiser** un document, après avoir vérifié les propositions.
2. **Écrire à l’IA** avec les vrais noms : ils sont remplacés avant la copie.
3. **Retrouver les vrais noms** dans la réponse, collée ou au format Word.

| Format | Limites |
| --- | --- |
| TXT | UTF-8, 1 Mio au plus. |
| Word (.docx) | 20 Mio au plus, sans macros ni mot de passe ; copie en Markdown. |
| PDF | 32 pages et 16 Mio au plus ; copie en Markdown ; la lecture des pages numérisées peut se tromper. |
| Enregistrements (M4A, MP3, WAV, AAC) | 3 heures et 2 Gio au plus ; transcription à relire, surtout les noms. |

La mise en page et les images ne sont pas reprises dans les copies Markdown.

```mermaid
flowchart TD
    A[Document ou enregistrement] --> B[Texte : lecture, OCR ou transcription]
    B --> C[Détection des noms et données]
    C --> D[Revue par vous]
    D --> E[Copie avec noms de remplacement]
    D --> G[Correspondances locales protégées]
    E --> H[IA de votre choix]
    H --> I[Réponse rapportée dans PseudoCraft]
    I --> J[Vrais noms remis]
    G --> J
```

### Modèles utilisés

| Rôle | Modèle | Licence |
| --- | --- | --- |
| Noms et données | GLiNER2.5 Multi (Base), Fastino, converti en ONNX | Apache-2.0 (encodeur MIT) |
| Transcription | Parakeet Ultra, Moondream (base NVIDIA) | CC-BY-4.0 |
| Qui parle | Nemotron 3 Diarization, NVIDIA | OpenMDW-1.1 |
| Pages numérisées et tableaux | Ocrs, PP-OCRv5, PP-LCNet, SLANet+ | CC-BY-SA-4.0 (détecteur Ocrs), Apache-2.0 |

Détails et attributions : [MODELS.md](tools/m3b/licenses/MODELS.md).

## Limites et confidentialité

La détection peut manquer une information personnelle ; l’OCR et la transcription commettent des erreurs. Les contrôles techniques vérifient le traitement et l’export, pas l’absence de données sensibles. Les documents hors des limites sont refusés.

L’application fonctionne sur le processeur, sans serveur ni télémétrie. Le réseau sert à l’installation des modèles, à votre demande, et à la mise à jour : au démarrage, sauf si vous le coupez dans les Réglages, PseudoCraft demande à GitHub s’il existe une version plus récente, et ne la télécharge que si vous cliquez. Aucun document n’est envoyé ([détails](docs/security.md#updates-of-the-portable-build)). Les correspondances restent sur l’ordinateur, protégées par votre compte Windows : une copie ne se restaure que sur ce compte, et supprimer un dossier efface ses correspondances. Le texte envoyé à une IA extérieure est soumis aux pratiques de ce service.

## Licences

L’utilisation est gratuite, y compris professionnelle ; la modification, la redistribution et la revente ne sont pas autorisées, et le logiciel est fourni sans garantie : voir [LICENSE](LICENSE). Ce n’est pas une licence open source. Les composants et modèles tiers gardent leurs propres licences, qui priment pour eux ; voir aussi l’[audit des licences](docs/model-license-audit.md).

## Développer et contribuer

Le moteur est écrit en Rust ; l’interface utilise Tauri, React, TypeScript et Vite. Pour construire le ZIP portable Windows x64, la procédure documentée utilise WSL sur un hôte Windows avec notamment Rust 1.95.0, Node.js 24, les outils MSVC et le SDK Windows, PowerShell, LLVM, Ninja et Python 3.11+ pour certaines étapes de construction. Python n’est pas requis pour utiliser l’application produite.

Depuis la racine du dépôt, après installation des prérequis décrits dans le [guide de développement](docs/development.md#construire-le-zip-portable-windows-x64-depuis-wsl) :

```bash
./scripts/build-portable-windows-from-wsl.sh --names
```

Le script produit un ZIP de développement sous `target/portable-windows/`. Avec `--release` en plus, il exige un arbre Git propre et produit le ZIP publié, nommé d’après la version, avec son empreinte SHA-256 ; il reste à le [signer et publier](docs/development.md#publier-une-version). Le guide précise notamment la configuration de LLVM, les dépendances natives et les vérifications Windows. Les contributions sont à préparer sur une branche issue de `develop`, puis à proposer par pull request vers `develop`. Utilisez des données synthétiques pour les tests et consultez les [instructions de développement](docs/development.md) et les [exigences de sécurité](docs/security.md).
