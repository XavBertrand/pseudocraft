<p align="center">
  <img src="apps/desktop/src/assets/icone.svg" alt="Icône PseudoCraft" width="120">
</p>

# PseudoCraft

PseudoCraft est une application de bureau Windows 11 x64 conçue pour pseudonymiser localement des documents juridiques en français. Elle remplace les données détectées par des pseudonymes cohérents, puis permet de restaurer les valeurs d’origine dans une réponse copiée, par exemple après utilisation d’un assistant de rédaction.

<!-- Emplacement réservé : ajouter ici une démonstration animée (GIF ou lien vers une vidéo). -->

## En un coup d’œil

- **Traitement local** : analyse sur CPU, sans serveur applicatif ni télémétrie. Les modèles vérifiés sont réutilisés hors ligne ; leur installation explicite peut nécessiter un téléchargement.
- **Pseudonymisation réversible** : les correspondances sont conservées localement et protégées par Windows DPAPI. Elles permettent de restaurer un texte contenant les pseudonymes produits.
- **Revue humaine** : les propositions et les ambiguïtés sont présentées avant l’export. La détection automatique peut manquer des données : relisez toujours le résultat avant de le partager.
- **Documents** : le parcours TXT est la référence actuelle. Les travaux en cours étendent la prise en charge aux PDF et aux documents Word DOCX ; leur disponibilité dépend de leur intégration et de la qualification de chaque profil.

Pour les PDF, les travaux couvrent l’extraction du texte et l’OCR local des pages numérisées, ainsi que la production de sorties à partir du texte traité. Pour les DOCX, un parcours dédié est en préparation. La prise en charge ne signifie pas que toutes les mises en page, images ou structures de ces formats sont acceptées ou conservées. Consultez la [feuille de route](docs/roadmap.md) pour les profils et les limites de qualification.

## Comment ça fonctionne

```mermaid
flowchart TD
    A[Document local] --> B[Extraction du texte<br/>et OCR si nécessaire]
    B --> C[Détection des données sensibles]
    C --> D[Revue et décisions de l’utilisateur]
    D --> E[Attribution de pseudonymes cohérents]
    E --> F[Contrôles et export du document pseudonymisé]
    E --> G[Dictionnaire local protégé]
    F --> H[Utilisation du texte pseudonymisé]
    H --> I[Coller la réponse dans PseudoCraft]
    G --> J[Restauration locale]
    I --> J
```

Les contrôles vérifient le traitement et la cohérence de l’export ; ils ne prouvent pas que toutes les données personnelles ont été détectées. Les opérations concernées sont bloquées si les ressources nécessaires ou les contrôles obligatoires échouent.

## État du projet

PseudoCraft est en cours de qualification. Le gate M4 de distribution Windows pour le parcours TXT reste ouvert ; les PDF et DOCX suivent des validations indépendantes avant toute annonce de disponibilité en production. Voir la [roadmap](docs/roadmap.md), les [critères M4](docs/milestones/M4-tasks.md) et les [exigences de sécurité](docs/security.md).

## Benchmarks et performances

Les résultats et performances attendues seront ajoutés après exécution et analyse des campagnes de mesure. Le [protocole de qualification](benchmarks/m7/README.md) décrit les comparaisons prévues.

## Développement

L’aperçu navigateur est une maquette : utiliser uniquement des fichiers et textes synthétiques. Avec Rust 1.95.0 et Node.js 22.12+ (22.x) ou 24.x :

```bash
cd apps/desktop
npm ci
npm run dev
```

Depuis WSL, ouvrir [http://localhost:1420](http://localhost:1420) dans le navigateur Windows. Pour les prérequis, les builds et les vérifications, consulter les [instructions de développement](docs/development.md).

## Code and third-party model licenses

The repository is public, but it does not currently state an open-source
license for PseudoCraft's own code. The root [LICENSE](LICENSE) is a scope
notice, not a software license grant. Third-party components retain their
own terms.

The models are separate downloads, not embedded in the application or its
installer. The [OCR model release](https://github.com/XavBertrand/pseudocraft/releases/tag/models-ocr-v1)
contains the Ocrs detector (CC BY-SA 4.0) and the two Paddle-derived models
(Apache-2.0). The [GLiNER model release](https://github.com/XavBertrand/pseudocraft/releases/tag/model-m2-1fcf13e-aaa003a)
contains the Apache-2.0 export and preserves the MIT terms for mDeBERTa
materials. The application verifies the files it loads; this does not
limit copying, modification or redistribution outside PseudoCraft as
permitted by the applicable model license. See the [license audit and
attributions](docs/model-license-audit.md) and the [offline model guide](docs/models-hors-ligne.md).
