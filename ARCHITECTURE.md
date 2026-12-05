# Architecture de PseudoCraft

PseudoCraft traite et restaure les documents **localement**. Ce document décrit les
responsabilités à conserver lorsqu’un parcours s’agrandit, ainsi que les frontières
que les tests doivent protéger. Pour les formats et garanties effectivement
livrés, voir [formats pris en charge](docs/supported-formats.md) et
[exigences de sécurité](docs/security.md).

## Chemin document

```text
Interface React    choisir ou déposer un document; afficher son résultat
        |
Pont Tauri         vérifier le dossier actif et l’opération; ouvrir/annuler la demande
        |
Service Rust       reconnaître le format, admettre ou refuser explicitement
        |             |                                |
        |        TXT / PDF texte vérifié         PDF scanné, mixte ou incertain
        |             |                                |
        |        projection vérifiée            projection OCR page par page
        |             |                         comparer/corriger ou signaler une omission
        |             |                                |
        |             +--------- revue des entités ---+
        |                         décision de l’utilisateur
        |                                |
Stockage Rust      publier depuis la révision productrice et permettre la restauration
                   PDF issu de l’OCR : reconstruire à partir du texte approuvé seulement
```

- **React** : affichage, navigation, états locaux, sélection et verdicts de revue.
  Choisir ou déposer le même document déclenche la même intention, sans appeler
  une seconde boîte de dialogue lorsque la voie OCR est choisie. Le frontend ne
  décide pas à partir du type MIME du navigateur si un PDF est lisible, ne reçoit
  pas son chemin natif et ne retient pas le contenu dans le stockage du navigateur.
- **Pont Tauri** : les commandes, la boîte de dialogue et l’événement glisser-
  déposer sont des adaptateurs. La classification, le changement de voie, la
  sélection du dossier et le début d’une opération doivent être partagés, pas
  dupliqués selon l’origine du geste. Garder explicites l’annulation de la boîte,
  le refus, l’aperçu et la revue. Porter le périmètre du dossier et vérifier que
  le résultat n’est pas devenu obsolète avant affichage ou création d’une session.
- **`anonym-service`** : validation d’accès aux fichiers et décision de routage
  selon l’admission réelle. Le choix de fichier ne relâche ni les contrôles
  d’identité/taille, ni le préflight PDF. Le parcours de PDF texte et de TXT
  doit rester disponible indépendamment de l’état du modèle OCR. Un scan ne
  doit pas nécessiter l’initialisation de GLiNER uniquement pour produire son
  aperçu. Les refus chiffrés, actifs, hors limites ou à lecture non sûre ne
  deviennent pas automatiquement des succès sur un autre chemin.
- **`anonym-core`** : reconnaissance d’entités et substitutions, sans types
  Tauri, dossiers SQLite ou API Win32. GLiNER s’initialise lorsqu’une vraie revue
  en a besoin. Le résultat d’OCR et l’absence de zone signalée ne constituent
  jamais une preuve d’absence de données personnelles.
- **Stockage / export** : les décisions approuvées sont associées à la bonne
  révision. SQLite/DPAPI, vérification de l’export et restauration sont distincts
  de la lecture du document. Ne jamais créer un brouillon exportable à partir
  d’un aperçu seul. Une transcription OCR acceptée au niveau du document rejoint la revue existante.
  La lecture OCR et la revue humaine ne garantissent pas la détection exhaustive
  des données personnelles. Le PDF issu de l’OCR est un document neuf, non une
  retouche des pages originales. L’export Markdown reste hors périmètre.

## Points d’entrée dans le dépôt

| Couche | Fichiers et contrat |
| --- | --- |
| Interface | [CaseWorkspace](apps/desktop/src/CaseWorkspace.tsx) envoie l’intention d’import. [OcrPreview](apps/desktop/src/components/OcrPreview.tsx) affiche l’original et une transcription à corriger si nécessaire puis à accepter pour tout le document avant la revue des entités ; [ModelTools](apps/desktop/src/components/ModelTools.tsx) traite les actions sur les modèles hors de l’import. |
| Adaptation native | [experimental/import_document.rs](apps/desktop/src-tauri/src/experimental/import_document.rs) partage l’orchestration entre le dialogue et le dépôt, publie un état borné et retourne des types distincts pour revue et aperçu OCR. |
| Admission | [anonym-service/document.rs](crates/anonym-service/src/document.rs) charge un instantané local, vérifie le contenu et distingue `ReviewInput` de `OcrInput`. Seul le premier rejoint directement la [revue du service](crates/anonym-service/src/storage/exports.rs) ; le second doit passer par une revue de transcription. Une ouverture PDFium ne requalifie pas un PDF en texte exportable. |
| Cycle de vie des modèles | [model_commands.rs](apps/desktop/src-tauri/src/experimental/model_commands.rs) et [model_cache.rs](apps/desktop/src-tauri/src/experimental/model_cache.rs) gèrent les commandes et le cache GLiNER; [cache OCR](crates/anonym-service/src/ocr_preview/cache.rs) gère les paquets OCR et orientation distincts. Le démarrage vérifie les actifs locaux; télécharger un paquet ou en importer un depuis une source locale autorisée reste séparé de l’analyse. |
| Aperçu et transport | [ocr_preview.rs](crates/anonym-service/src/ocr_preview.rs) est la façade qui expose les pages et coordonne [le reconnaisseur](crates/anonym-service/src/ocr_preview/recognizer.rs), [le protocole raster](crates/anonym-service/src/ocr_preview/frame.rs) et la structure. L’[adaptateur PDFium](crates/anonym-service/src/ocr_preview/pdfium.rs) vérifie les actifs et utilise uniquement `Inspect` et `Render` du broker Windows sur ce parcours. |
| Confinement | [Interface runtime du sandbox](crates/windows-sandbox/src/lib.rs) et [transport IPC](crates/windows-sandbox/src/launch/ipc.rs). Les sondes de qualification relèvent du [binaire de probe](crates/windows-sandbox/src/main.rs) et de sa feature dédiée, pas du contrat d’import. Le worker PDFium demeure une cible séparée de la fenêtre Tauri. |

## Frontières à maintenir

| Responsabilité | Périmètre et tests attendus |
| --- | --- |
| **Provisionnement des modèles** | UI : statuts et action de reprise. Service/cache : actifs épinglés, vérification d’intégrité, publication atomique, verrou, réutilisation hors ligne. Garder indépendants les états GLiNER et OCR et distinguer un cache vérifié d’une session chargée. Ne jamais contourner un filtrage réseau d’entreprise. |
| **Préflight et projection PDF** | Séparer la preuve d’admission, l’extraction native, la classification des pages et les budgets de rendu. La présence d’opérateurs texte ou de glyphes ne prouve ni exhaustivité, ni visibilité. Tester TXT, PDF natif, scanné, mixte, fichier corrompu/chiffré, limites et erreurs de modèle. |
| **Aperçu OCR** | Séparer rendu, transformations/coordonnées, moteur, reconstruction documentaire et couverture; pas d’OCR implicite sur une voie native vérifiée. Le renderer doit conserver les erreurs et les zones non résolues, le layout ne doit ni fabriquer des mots/cellules ni promouvoir l’approximation comme lecture prouvée. |
| **Worker PDFium Windows** | La voie empaquetée dépend d’une identité d’actifs épinglée, d’un broker, d’une frontière LPAC/AppContainer avec Job Object et de messages bornés. Ne pas tomber vers une exécution in-process ou moins confinée sur échec. Pas de chemins utilisateur, documents dans les logs, réseau, stockage DPAPI, ou droits implicites via des handles dans le worker. Le contenu revient via IPC, pas via un fichier intermédiaire. |
| **Qualification** | Les bancs, corpus publics synthétiques et résultats agrégés restent séparés de l’application. Les sondes Windows et les expériences Linux ne doivent pas fournir des fonctionnalités au produit par import implicite. Vérifier la frontière par les dépendances compilées et les fichiers effectivement empaquetés, pas seulement par l’emplacement du fichier. |

L’application conserve des limites à plusieurs étages : entrée, parseur,
géométrie/raster, durée/mémoire du worker, validation du protocole et couverture.
Le cache de modèles et le dossier de qualification ne sont pas un endroit où
déposer du texte/document d’un client. Toute analyse sur dossier existant reste
isolée du dossier actif lorsqu’il change; aucun résultat obsolète n’est repris
sur un autre dossier.

## Découpage et revues

1. **Entrée unique / orchestration** : choisir ou déposer → la même fonction de
   décision native → revue, aperçu ou refus typé. Tester l’annulation sans
   mutation, les dossiers changés pendant l’opération, les états modèles
   distincts, le refus multiple et l’accès à l’aperçu sans redéposer le fichier.
2. **Rendu / politique / transport** : garder un adaptateur étroit vers le
   renderer, un protocole borné avec tests de conformité, et une implémentation
   du sandbox distincte des sondes instrumentées. Ne pas faire dépendre la
   release d’un banc complet ; si une bibliothèque partagée est utilisée,
   documenter ses points d’entrée de production, le code accessible et les
   features de qualification.
3. **Développement incrémental** : séparer dans les commits le déplacement
   mécanique, les changements de comportement, les résultats et le packaging.
   Documenter les tailles de diff par catégorie et les déplacements significatifs.
   Les changements de sécurité, de downgrade/fallback ou de limites reçoivent
   leur propre revue et des témoins négatifs, même si le nombre de lignes baisse.
4. **Qualification Windows** : distinguer compilation/CI, contrôle synthétique
   du confinement, rendu réel dans le worker, packaging ZIP/Setup et essai sur
   Windows 11 standard/infrastructure cible. Ne pas qualifier une route OCR
   Windows du seul fait que des tests Linux ou React passent.

Voir [audit quantitatif et dette de la PR #18](docs/milestones/PR18-CONSOLIDATION-AUDIT.md)
pour les mesures reproductibles et les points de couplage relevés.



## Où intervenir

- **Nouveau format** : partir de `anonym-service::document`, ajouter une
  admission locale bornée et un test de contenu/détection. Ne créer un
  `ReviewInput` qu’avec les preuves de provenance/exhaustivité du format.
- **OCR et structure** : intervenir dans `recognizer`, `orientation` ou
  `structure` selon le changement. La fusion large reste expérimentale
  (`pdf-compat-research`). En production, la preuve native PDFCraft
  bornée peut être utilisée avec le rendu LPAC de la même page et un
  découpage compatible ; sinon utiliser le chemin OCR avec diagnostic.
  Préserver la provenance et le statut de chaque zone.
- **Modèles** : changer les pins, les tailles et les notices dans le cache
  concerné. Rejouer l’installation locale et un refus d’intégrité, sans
  téléchargement au lancement et sans ajouter de poids aux distributions.
- **Interface** : les états de revue passent par le contrat Tauri typé. La
  présence d’un candidat OCR ne change pas les règles d’export.
- **Futur export** : travailler côté service, depuis une revue validée et
  attachée à la révision; tester intégrité, couverture et restauration.
- **Confinement** : limiter les changements à `crates/windows-sandbox` et
  au worker indépendant. Rejouer les sondes derrière `probe` puis le test
  IPC du worker empaqueté. Un échec ne permet aucun repli hors LPAC.
