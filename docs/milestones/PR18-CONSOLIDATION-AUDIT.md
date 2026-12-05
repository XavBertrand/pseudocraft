# PR #18 : taille réelle, couplages et ordre de consolidation

## Révision auditée

Audit Git de la [PR #18](https://github.com/XavBertrand/pseudocraft/pull/18),
base `b511cc60fa56c196444e2b49b375148b222519d0`, tête
`0570bfa42ad90fdea668db9dacf93b6ba7662d4b`. La base fournie est
exactement la merge-base de ces deux SHA. Le diff à trois points mesure le
contenu de la PR à cette tête, pas la somme des modifications de ses
38 commits hors merges. Il compte **90 fichiers, +20 499 / −366 lignes**.
Les nombres ne décrivent ni la future branche de consolidation ni une
mesure de taille des exécutables.

| Catégorie exclusive par chemin | Fichiers | Ajouts | Suppressions |
| --- | ---: | ---: | ---: |
| Sources app et service, y compris tests intégrés à ces fichiers | 16 | 3 670 | 348 |
| Sources du worker livré, y compris chemins conditionnels et tests | 3 | 843 | 0 |
| Sources de la bibliothèque sandbox partagée avec qualification | 5 | 2 429 | 0 |
| Tests / exemples produit dans des fichiers dédiés | 5 | 1 089 | 15 |
| Bancs, sondes et qualification autonome (scripts/code) | 26 | 4 015 | 0 |
| Résultats / références JSON | 9 | 6 902 | 0 |
| Documentation | 14 | 1 183 | 0 |
| CI et assemblage | 3 | 170 | 2 |
| Manifestes Cargo et configurations d’ignorance | 6 | 44 | 1 |
| Verrous Cargo | 3 | 154 | 0 |
| **Total** | **90** | **20 499** | **366** |

**Lecture correcte :** environ 34 % des ajouts sont du JSON (mesures et
références), et 3 670 lignes sont dans les sources de l’app et du service.
En incluant les sources du worker et la bibliothèque Windows partagée,
la surface de source rattachée au produit représente **6 942 ajouts**
(ce n’est pas le nombre de lignes compilées en release : elle inclut les
tests en ligne et du code conditionnel/partagé). Le répertoire
`research/` contient à lui seul 58 fichiers, +14 693 lignes, **mais ne
peut pas être retranché en bloc**. Le [manifest du service](https://github.com/XavBertrand/pseudocraft/blob/0570bfa42ad90fdea668db9dacf93b6ba7662d4b/crates/anonym-service/Cargo.toml)
dépend de `research/pdf-compat/windows-sandbox` en aperçu Windows; le
[workflow de packaging](https://github.com/XavBertrand/pseudocraft/blob/0570bfa42ad90fdea668db9dacf93b6ba7662d4b/.github/workflows/windows-experimental.yml)
construit et épingle le worker `windows-confined` de
`research/pdf-compat/pdfium-worker`. Le reste du banc, notamment
l’extraction native Linux expérimentale, les rapports et les sondes
diagnostiques binaires, ne constitue pas un nouveau parcours applicatif
Windows. La séparation pertinente est le graphe de dépendances et la
composition du paquet, pas le dossier indiqué par le nom.

### Reproduire les chiffres

Avec les deux commits présents dans le clone local :

```sh
BASE=b511cc60fa56c196444e2b49b375148b222519d0
HEAD18=0570bfa42ad90fdea668db9dacf93b6ba7662d4b
git merge-base "$BASE" "$HEAD18"
git diff --shortstat "$BASE...$HEAD18"
git diff --shortstat "$BASE...$HEAD18" -- research/
git diff --numstat -M "$BASE...$HEAD18" | python3 -c '
from collections import defaultdict
import sys
tot = defaultdict(lambda: [0, 0, 0])
for row in sys.stdin:
    add, delete, path = row.rstrip("\n").split("\t")
    if path.endswith(".md"):
        label = "documentation"
    elif path.endswith("Cargo.lock"):
        label = "verrous Cargo"
    elif path.endswith(("Cargo.toml", ".gitignore")):
        label = "configuration"
    elif path.startswith((".github/", "tools/m3b/")):
        label = "CI/assemblage"
    elif path.endswith(".json"):
        label = "résultats/références JSON"
    elif path.startswith("crates/anonym-service/examples/") or ".test." in path:
        label = "tests/exemples dédiés"
    elif path.startswith(("apps/", "crates/")):
        label = "sources app/service"
    elif path.startswith("research/pdf-compat/windows-sandbox/src/") and path.rsplit("/", 1)[1] in {
        "lib.rs", "launch.rs", "dpapi_canary.rs", "net_policy.rs", "wfp_observation.rs"
    }:
        label = "bibliothèque sandbox partagée"
    elif path.startswith("research/pdf-compat/pdfium-worker/src/") and path.rsplit("/", 1)[1] in {
        "main.rs", "windows.rs", "seal.rs"
    }:
        label = "worker livré et branches conditionnelles"
    elif path.startswith(("tools/", "research/")):
        label = "qualification/recherche autonome"
    else:
        raise ValueError(path)
    tally = tot[label]
    tally[0] += 1
    tally[1] += int(add)
    tally[2] += int(delete)
for name, (files, additions, deletions) in sorted(tot.items()):
    print(f"{files:2}  +{additions:5} −{deletions:<3}  {name}")
'
```

Le classificateur fixe les chemins de ce diff; aucun fichier binaire ni
renommage n’est présent dans cette mesure. Ne pas réutiliser les catégories
sans les adapter quand du code a été déplacé. Comparer les diff avec détection
de renommages et lire les entrées Cargo/CI pour vérifier les dépendances
réelles. Un déplacement peut faire monter les deux colonnes sans modifier le
comportement.

## Couplages concrets à réduire

| Fichier à la tête auditée | Lignes base → tête | Dette réelle, pas seulement la taille |
| --- | ---: | --- |
| [Pont Tauri](https://github.com/XavBertrand/pseudocraft/blob/0570bfa42ad90fdea668db9dacf93b6ba7662d4b/apps/desktop/src-tauri/src/experimental/mod.rs) | 1 081 → 1 099 | Les gardes, les dossiers, les états modèles, l’export, le presse-papiers et le transport UI se mêlent. La boîte TXT/PDF et le dépôt passent par une revue, parfois démarrée avant de savoir si GLiNER est nécessaire; l’aperçu a sa propre boîte et session. Le verdict « aperçu possible » devient un message plutôt qu’un résultat de routage. |
| [Aperçu OCR](https://github.com/XavBertrand/pseudocraft/blob/0570bfa42ad90fdea668db9dacf93b6ba7662d4b/crates/anonym-service/src/ocr_preview.rs) | 366 → 1 022 | Façade document, projection native, routage PDFCraft/PDFium, géométrie, rendu, modèle ORT, conversion et code réservé à la recherche ont des raisons différentes de changer. La façade doit déléguer, tout en conservant exactement états, masques et coordonnées. |
| [Préflight PDF](https://github.com/XavBertrand/pseudocraft/blob/0570bfa42ad90fdea668db9dacf93b6ba7662d4b/crates/anonym-service/src/pdf/preflight.rs) / [admission raster](https://github.com/XavBertrand/pseudocraft/blob/0570bfa42ad90fdea668db9dacf93b6ba7662d4b/crates/anonym-service/src/pdf/preflight/raster_preview.rs) | 1 326 → 1 432 / 395 → 918 | La politique d’admission, la vérification xref/stream, l’inventaire par page et les budgets raster doivent rester testables indépendamment. Ne pas les remplacer par « PDFium l’a ouvert ». |
| [Lanceur Windows](https://github.com/XavBertrand/pseudocraft/blob/0570bfa42ad90fdea668db9dacf93b6ba7662d4b/research/pdf-compat/windows-sandbox/src/launch.rs) / [binaire de qualification](https://github.com/XavBertrand/pseudocraft/blob/0570bfa42ad90fdea668db9dacf93b6ba7662d4b/research/pdf-compat/windows-sandbox/src/main.rs) | 0 → 1 152 / 0 → 963 | Profil, token, ACL, création des pipes, gestion de Job Object, délai et transport engagent une même frontière. Mais les diagnostics et sondes (DPAPI, WinHTTP, WFP) ne devraient pas faire partie du contrat runtime. La bibliothèque déclare déjà une API de broker étroite, mais compile des modules diagnostics avec `allow(dead_code)`; réduire la dépendance au code plutôt que le déplacer à l’identique. |
| [Aperçu React](https://github.com/XavBertrand/pseudocraft/blob/0570bfa42ad90fdea668db9dacf93b6ba7662d4b/apps/desktop/src/components/OcrPreview.tsx) | 39 → 191 | L’écran doit afficher et piloter l’aperçu, non décider s’il faut remettre le fichier dans une autre boîte. Partager l’intention d’import via le contrat IPC, pas en répétant la décision dans React. |

## Séquence proposée et vérifications

1. **Un seul geste et une seule décision** : picker/dépôt → décision Rust → revue
   ou aperçu. Couvrir d’abord les régressions : annuler sans modifier le
   dossier, ne rien faire avec un glisser multiple, aucune fuite de chemin,
   ouvrir précisément la révision active, et ne jamais passer une prévisualisation
   à la fonction d’export. Initialiser chaque moteur seulement sur la voie
   qui en a besoin; une indisponibilité n’équivaut pas à un document refusé.
2. **Isoler par responsabilité plutôt que renommer** : extraire activations des
   modèles et orchestration d’import du pont; mettre renderer/admission,
   reconnaissance et géométrie dans des modules testables. Garder les API de
   lecture existantes comme façade étroite, les vérifications de limites au
   même étage, et tester que les messages/coordonnées restent cohérents.
3. **Séparer la qualification du runtime** : absence de dépendance vers des
   exécutables/bancs uniquement diagnostiques; séparer contrat de transport,
   lanceur minimum, worker et tests. Ne retirer ou désactiver aucune barrière
   de sécurité pour réduire les LOC. Comparer la liste des fichiers ZIP/Setup,
   attester le hash du worker et vérifier le comportement fail-closed.
4. **Rendre les résultats maintenables** : garder les protocoles, rapports
   décisionnels et petites références reproductibles; stocker la sortie brute
   agrégée au niveau adapté, sans contenu client ni poids dans Git. Ne pas
   effacer les preuves déjà nécessaires à une décision ni requalifier le
   résultat de l’OCR grâce à ce seul refactoring.

Cet audit est une lecture de Git et du code à des SHA précis. Il ne valide pas
le comportement sur Windows, la qualité OCR sur des documents réels, la
constitution des artefacts ZIP/Setup de la consolidation ni une nouvelle
fonction d’export. Ces résultats doivent être annoncés séparément et seulement
après exécution sur le bon candidat.

## Après consolidation

Les deux colonnes ci-dessous sont comparées à la même base. La ventilation
plus fine sépare aussi le frontend, les fichiers de tests et les sondes.
Les modules source contiennent toujours des tests en ligne. Par convention,
on exclut ce rapport de sa propre mesure. Les déplacements sont évalués
par chemin, sans attribuer leur coût à une nouvelle dépendance.
Reproduction, depuis la racine :

```sh
python tools/consolidation/diff_inventory.py b511cc6 0570bfa HEAD
```

| Catégorie | Avant : fichiers, + / − | Après : fichiers, + / − |
| --- | ---: | ---: |
| Bancs et expérimentations | 17, +2040 / −0 | 19, +2245 / −0 |
| CI et assemblage | 3, +170 / −2 | 3, +174 / −2 |
| Documentation | 14, +1183 / −0 | 17, +1412 / −1 |
| Fichiers de verrouillage Cargo | 3, +154 / −0 | 3, +154 / −0 |
| Frontend React, TypeScript et styles | 5, +204 / −24 | 7, +389 / −97 |
| Frontend de démonstration | 0, +0 / −0 | 1, +6 / −3 |
| Manifestes, capacités et configuration | 6, +44 / −1 | 7, +81 / −4 |
| Rust production ou sécurité partagée | 18, +6407 / −324 | 32, +8014 / −803 |
| Résultats, métriques et références JSON | 9, +6902 / −0 | 9, +6902 / −0 |
| Sondes et qualification | 7, +1859 / −0 | 9, +1836 / −0 |
| Tests et fixtures dans des fichiers dédiés | 8, +1536 / −15 | 8, +1608 / −64 |
| **Total** | 90, +20499 / −366 | 115, +22821 / −974 |

Les chiffres ne justifient pas de supprimer les preuves historiques : les
6 902 lignes JSON de références et de mesures n’ont pas changé.
La surface totale augmente avec l’import unique, l’installation hors ligne
et leurs tests. La réduction recherchée concerne la responsabilité des gros
modules et le code accessible en production, pas le total du diff.

| Action | Résultat |
| --- | --- |
| Fusionné | Ouverture par boîte de fichiers et dépôt natif dans `experimental/import_document.rs`. |
| Supprimé | Commande, permissions et deuxième zone de sélection OCR ; notification de contournement par redépôt ; provisionnement automatique réseau. |
| Déplacé | Les crates Rust PDFium et LPAC quittent `research/`; les scripts, journaux de décision et bancs y restent. Le probe LPAC, les comparaisons historiques réseau et le canari DPAPI sont désormais réservés à la feature `probe`. |
| Extrait | Chargement local des modèles, parsing strict des trames raster, reconnaissance et attestation LPAC/transport sont séparés. |
| Créé | Admission commune par instantané local, résultat typé et progression/annulation par identifiant de tâche ; gestion sélective des modèles dans Options ; import et préparation locale épinglés. |
| Conservé | PDFCraft natif vérifié, révisions et DPAPI, contre-preuves synthétiques, modèles et versions existants. Pas de nouveau moteur ni dépendance de réseau du worker. |

**Limites produit.** Un PDF textuel dont la projection est vérifiée passe
en revue pseudonymisable; les autres PDF admis par le worker sont lus page
par page en aperçu. Le chemin PDFium généraliste analyse le raster, ne
certifie pas la fusion native/OCR des documents hybrides et reste hors
export. Une annulation invalide le résultat à une frontière entre étapes
et ne force pas l’interruption immédiate d’une inférence en cours.
Les originaux et la base du dossier ne changent pas en cas d’annulation.


## Taille des principaux fichiers refactorisés

Instantanés **avant** (`0570bfa`, dernier candidat avant consolidation) et
**après** (`e4fe1fa`, candidat consolidé), indépendamment des modifications
documentaires ultérieures. Comptage des lignes physiques, commentaires,
lignes vides et tests inclus. Pour un fichier déplacé, comparer son point
d’entrée à l’ancien chemin, puis lire les modules extraits à droite.

| Fichier ou responsabilité | Avant | Après | Où est passée la responsabilité |
| --- | ---: | ---: | --- |
| Pont Tauri : `experimental/mod.rs` | 1 099 | 848 (−23 %) | Import commun et annulation : `import_document.rs` (350) ; commandes de modèles : `model_commands.rs` (198). |
| Façade du service : `ocr_preview.rs` | 1 022 | 609 (−40 %) | Validation du raster : `frame.rs` (205) ; préparation d’image et reconnaissance : `recognizer.rs` (245). L’admission du document est dans `document.rs` (274). |
| Lanceur LPAC : `windows-sandbox/src/launch.rs` | 1 152 | 530 (−54 %) | `launch/ipc.rs` (208), `profile.rs` (199), `token.rs` (190), `probe.rs` (181, qualification seulement). |
| Entrée de la sonde : `windows-sandbox/src/main.rs` | 963 | 60 (−94 %) | `probe/gate.rs` (607) et `probe/legacy_network.rs` (325), exclus du build du produit. |
| Inventaire WFP : `wfp_observation.rs` | 648 | 387 (−40 %) | La collecte historique d’événements est dans `wfp_observation/events.rs` (287, qualification). |
| Adaptateur de rendu : `ocr_preview/pdfium.rs` | 342 | 453 (+32 %) | Contrats géométriques explicités et tests de validation du raster, plus la fixture d’intégration qui passe par l’admission commune. |
| Cache GLiNER : `experimental/model_cache.rs` | 375 | 473 (+26 %) | Vérification locale et import du pack, avec tests. |
| Cache OCR : `ocr_preview/cache.rs` | 265 | 357 (+35 %) | Import local des fichiers épinglés et de l’orientation facultative, avec tests. |
| Orchestration frontend : `CaseWorkspace.tsx` | 652 | 690 (+6 %) | Progression et annulation ; panneau de modèles distinct `ModelTools.tsx` (56). |
| Affichage de revue : `OcrPreview.tsx` | 191 | 192 (+1) | Ajout du signalement de résolution réduite. |
| Binaire de rendu PDFium : `pdfium-worker/src/main.rs` | 627 | 629 (+2) | Déplacé dans `crates/` ; même rôle et mêmes commandes. |

La baisse porte sur les gros **points d’entrée**, pas sur la quantité
totale de Rust : la séparation ajoute des interfaces, et l’import local
ajoute du comportement et des tests. La séparation de la sonde réseau
s’appuie sur la feature Cargo `probe`, pas sur une simple convention de
nommage. Ces tailles mesurent ce que l’on doit lire fichier par fichier ;
elles ne mesurent ni la complexité cyclomatique ni la qualité OCR.

Exemples pour reproduire les comptages :

```sh
git show 0570bfa:apps/desktop/src-tauri/src/experimental/mod.rs | wc -l
git show e4fe1fa:apps/desktop/src-tauri/src/experimental/mod.rs | wc -l
git show 0570bfa:research/pdf-compat/windows-sandbox/src/launch.rs | wc -l
git show e4fe1fa:crates/windows-sandbox/src/launch.rs | wc -l
```
