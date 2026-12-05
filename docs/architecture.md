# Architecture de PseudoCraft
code
**État vérifié au 1er décembre 2026.** Le point de départ est le commit `1621614`. Le moteur TXT est opérationnel. L’acceptation M4 du package Windows reste ouverte. Les choix ci-dessous constituent l’architecture cible. Les [jalons et mesures historiques](PROJECT_STATE.md), la [traçabilité](requirements-traceability.md) et les [écarts avec Python](migration-from-python.md) conservent leurs preuves.

## Audit du workspace avant C01

| Surface | Implémentation et vérification | Frontière à faire évoluer |
| --- | --- | --- |
| [Workspace](../Cargo.toml) et [core](../crates/anonym-core/src/lib.rs) | Trois membres, Rust 2024, MSRV déclaré 1.95. Le core est indépendant de Tauri et de Windows. Le module racine contient aussi le contrat et l’état du mock. Les types de fichier du mock incluent Office. | Conserver les DTO historiques pendant la migration TXT. L’éligibilité d’un vrai fichier vient de l’adaptateur et de son profil qualifié. |
| [Inférence](../crates/anonym-core/src/inference.rs) et [backend](../crates/anonym-core/src/inference/direct.rs) | `InferenceEngine` reçoit texte, labels et seuil et rend des `EntitySpan` typés. Le feature `native` active ORT dynamique et Hugging Face tokenizers. Modèle épinglé, auto-test, CPU quatre threads, limite encodeur 384, découpage initial à 800 caractères puis contexte recouvrant et reprise selon le budget. Les erreurs remontent jusqu’au refus. | Garder le contrat et les paramètres. Construire les fenêtres documentaires en amont et préserver les offsets lors des fusions. |
| [Détection et règles](../crates/anonym-core/src/txt/detection.rs) | `DetectionReport`, catégories et provenance des spans. Règles structurées, arbitrage des recouvrements et propagation contextualisée. Bornes UTF-8 demi-ouvertes vérifiées. Certaines règles lisent le voisinage, les sauts de ligne ou les en-têtes de tableaux. | Extraire les opérations sur texte UTF-8 et préserver les séparateurs/contextes dont dépendent les règles. Garder décodage BOM et fichier dans TXT. |
| [Génération et restauration](../crates/anonym-core/src/txt/pseudonyms.rs) | `TxtSession` utilise une graine, normalise les clés, associe formes et alias corroborés, réserve les valeurs, contrôle les collisions et génère selon catégorie, forme et genre reconnu. Le rewrite clone l’état de travail, vérifie l’inverse et le round-trip avant de publier la révision. La restauration cherche les plus longues clés exactes aux frontières valides, en un passage sans cascade. Les occurrences exactes du document et la restauration de texte libre ont des garanties distinctes. | Séparer la réservation et la vérification métier du rendu TXT, puis confirmer l’émission effective via le validateur documentaire. |
| [Workspace réel](../apps/desktop/src-tauri/src/experimental/workspace.rs) et [commandes](../apps/desktop/src-tauri/src/experimental/mod.rs) | Brouillon unique avec jeton, validation native des ajouts/exclusions, révision du dictionnaire liée à l’artefact, identifiant et bail de sélection. Une approbation crée une session par document, réinitialisable. Chargement du modèle et opérations bloquantes hors UI, garde exclusive et états de progression par étape. Picker/revue annulables. L’inférence ONNX lancée se termine avant la prochaine importation. | Service headless pour la garde, la progression, les états, l’annulation coopérative et les dossiers multiformats. Aucune reprise durable de cas, base SQLite ou DPAPI de mapping implémentée. |
| [React](../apps/desktop/src/App.tsx), [revue](../apps/desktop/src/components/ReviewDialog.tsx) et [capabilités](../apps/desktop/src-tauri/capabilities/main.json) | Revue par ajout/exclusion et conversion explicite entre indices UTF-16 UI et offsets UTF-8 natifs. Restauration débouncée, abandon des résultats périmés et effacement à la sélection/réinitialisation. Fenêtre locale et commandes étroites. Démo native et preview Vite synthétiques. | Garder une UI qui référence des segments et des révisions plutôt que des objets Craft. |
| [Fichiers](../apps/desktop/src-tauri/src/experimental/files.rs) | TXT UTF-8 jusqu’à 1 MiB, lecture bornée en lecture seule, BOM/CRLF préservés. Restrictions Windows sur chemins et identité, staging et vérification des octets. Save As refuse les alias de sources connues et exige confirmation pour remplacer un TXT existant. Révélation et copie revérifient identité et octets exportés. | Partager l’autorité sur l’entrée et la publication avec le service. Conserver les tests Windows et qualifier les courses de répertoire encore ouvertes. |
| [Cache modèle](../apps/desktop/src-tauri/src/experimental/model_cache.rs), [CI](../.github/workflows) et [assemblage](../tools/m3b/assemble-experimental.ps1) | Tests headless par fixtures et test GLiNER avec actifs explicites. Trois workflows historiques pour benchmark, démo et build réel. Windows MSVC via stable, portable ZIP et NSIS avec DLLs CPU et inventaire. Cache vérifié du modèle persisté séparément, téléchargé depuis la release épinglée si nécessaire. Le poids du modèle est absent des bundles actuels. | L’autonomie à la première utilisation sur poste vierge réclame un kit offline avec actifs préinstallables. Elle est distincte du démarrage avec cache valide déjà démontré. |
| Mémoire | TXT et sortie matérialisés avec brouillon, rapport et dictionnaires en mémoire. La limite par entrée ne borne pas la mémoire cumulée des sessions ni celle d’ORT/WebView2. M3A a mesuré environ 1 883 MiB de RSS headless sur la machine de développement. Pas de preuve de capacité sur un poste 8 Go pour les futurs moteurs. | Budgets cumulés, traitement de pages et désallocation à la demande. [Mesures à produire](testing-strategy.md). |

Le [gate M4](milestones/M4-tasks.md) distingue les anciens tests natifs, un parcours automatisé sur le package, et les vérifications manuelles encore ouvertes. Les tests de démonstration Office couvrent seulement la sélection simulée ou les refus. PDF, DOCX, XLSX, PPTX et OCR sont absents du backend réel.

## Persistance et intégration desktop C01

`anonym-service` contient le référentiel de dossiers, le schéma SQLite et la protection native Windows. Le service consomme un instantané métier versionné fourni par `anonym-core`. La reconstruction rétablit les index de collision et l’automate de restauration en mémoire. L’instantané ne contient ni document complet, ni objet de l’adaptateur, ni identité de fichier native. Le desktop expérimental utilise le service pour le journal, la publication, la récupération et l’historique. Tauri conserve une seule revue et la génération de sélection de la fenêtre. React affiche les états et choisit la révision de restauration. Le moteur charge GLiNER à l’import après la sélection du dossier. [Schéma et périmètre C01](milestones/C01-tasks.md)

## Dépendances cibles

```mermaid
flowchart TD
    D[Desktop Tauri] --> S[anonym-service]
    C[CLI future] --> S
    M[MCP local futur] --> S
    S --> K[anonym-core]
    S --> T[Adaptateur TXT]
    S --> P[Adaptateur PDF optionnel]
    S --> O[Adaptateurs Office optionnels]
    S --> B[Stockage natif SQLite et DPAPI]
    P --> L[PDFCraft et craft-pdf]
    O --> A[Craft-libs Office]
    P --> R[OCR transversal optionnel]
    O --> R
    I[Adaptateur image futur] --> R
    S --> I
```

- **`anonym-core`** conserve l’inférence via le feature existant et possède les types métier, la génération, les révisions logiques et la restauration. Les bibliothèques documentaires restent dans leurs adaptateurs. Déplacer le backend ONNX uniquement si un besoin de compilation ou de distribution le justifie.
- **`anonym-service`** devient la seule nouvelle crate de produit nécessaire pour partager l’orchestration avec plusieurs hôtes. Ses modules portent le contrat documentaire, TXT, le stockage et les vérificateurs de publication. Au premier jalon de persistance, extraire uniquement le référentiel de dossiers et les points d’intégration nécessaires. DPAPI est un module `cfg(windows)` avec faux protecteur réservé aux tests et échec explicite hors Windows en mode durable. Les tests headless n’exigent ni Tauri ni DPAPI.
- **PDF, Office et OCR** démarrent en modules à features distincts derrière le contrat. Extraire une crate par famille seulement si les graphes de compilation, les consommateurs ou l’isolation le justifient. Factoriser OPC dès le deuxième profil Office si les préconditions sont identiques. Une crate `anonym-craft` commune créerait aujourd’hui un point de couplage entre révisions indépendantes.
- **Desktop** conserve dialogues, presse-papiers, sélection et IPC. CLI et MCP seront des hôtes fins. MCP utilisera stdio local et des capacités explicites, sans listener. Un processus OCR borné peut être ajouté après mesure. Il est lancé à la demande, reçoit des pixels et rend des résultats structurés par IPC borné. Le magasin et le dictionnaire restent dans le parent.

Le [contrat documentaire](document-abstraction.md) définit les responsabilités et le graphe des états. Les [choix Craft](craft-integration.md) détaillent PDF, OCR et Office. La [politique de confidentialité](security-policy.md) lie validation, stockage et export.

## Office profiles for M4A–M4C

Les profils historiques M4A–M4C sont reportés aux jalons C09–C11. Leurs critères de fidélité et de confidentialité sont repris par la [matrice des formats](supported-formats.md). La comparaison transformation ciblée et reconstruction figure dans la [stratégie Craft](craft-integration.md#office).
