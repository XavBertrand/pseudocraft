# C01E — Qualification technique du desktop TXT

**C01 et M4 restent ouverts.** Examen du 1er décembre 2026 à partir de `f1dc1fe3d13b99204c8b3191494b8ab90a549866`, dernier commit d’intégration desktop. Les preuves automatisées et les essais utilisateur ont des périmètres distincts. [Critères C01](C01-tasks.md) · [Critères M4](M4-tasks.md) · [Checklist Windows](C01E-validation.md)

## Candidat local

Le candidat local part de `7d8f6a4` avec les changements de préparation des modèles au démarrage et d’aperçu OCR pour les scans et PDF mixtes. Il a été compilé depuis WSL pour Windows x64 MSVC et assemblé dans `target/m4-model-startup/final/`. Il reste à effectuer la [qualification sur VM propre](C01E-validation.md).

| Artefact | Taille (octets) | SHA-256 |
| --- | ---: | --- |
| `PseudoCraft-Windows-x64-Portable.zip` | 19 694 513 | `f787d191940fb41450d0c936c45b54e53fe8228f38f3bee7b6b4d01b4833c1e8` |
| `PseudoCraft-Windows-x64-Setup.exe` | 312 580 304 | `0a8bf7d7d5e308f7ea83b83872c6087939795eda6a7aac6489f6b22002aaf148` |

Les 15 entrées du manifeste du ZIP ont passé la vérification. La comparaison après extraction de Setup confirme 13 fichiers applicatifs identiques au ZIP et la présence du programme d’installation WebView2 hors ligne. Le SHA-256 de l’exécutable commun est `dc368b2b7b9e515627474d63e6d74068c06e4a03cecc52c903f971e951eb8a49`.

## Candidat Windows

Les artefacts ci-dessous conservent les preuves du 1er décembre.

Windows 11 x64, produit « PseudoCraft TXT expérimental » 0.1.0, identifiant Tauri `fr.anonymapp.experimental`. Les fichiers à prendre sont `PseudoCraft-Windows-x64-Portable.zip` et `PseudoCraft-Windows-x64-Setup.exe` du [run Windows TXT 46602085465](https://github.com/XavBertrand/pseudocraft/actions/runs/46602085465), associé au SHA complet ci-dessus. Les assemblages M4 historiques portent les mêmes noms.

| Artefact du run | Taille (octets) | SHA-256 publié par GitHub Actions |
| --- | ---: | --- |
| [Portable ZIP, 15464742554](https://github.com/XavBertrand/pseudocraft/actions/runs/46602085465/artifacts/15464742554) | 12 940 011 | `1cb84e0733bf5ffb9dadec1da13561a0f8ea670eaba1f2a80cf411df94045969` |
| [Setup NSIS, 15464128993](https://github.com/XavBertrand/pseudocraft/actions/runs/46602085465/artifacts/15464128993) | 307 083 950 | `a97bd1147eb4ecb3516d8d3643693d6820591be892ee799b5f1c648844de4dac` |

Le ZIP utilise le runtime WebView2 du système. Setup est configuré pour incorporer l’installeur WebView2 hors ligne. Les deux parcours attendent les DLL CPU ONNX Runtime 1.24.3, les notices et les quatre DLL CRT app-local. SQLite est lié dans le binaire. Les poids GLiNER font l’objet d’un téléchargement distinct au premier import sur cache vide ou en réparation. Une installation vierge sans cache exige donc une connexion pour le premier traitement. Avec le cache vérifié du même profil, le parcours est prévu hors ligne. Le manifeste modèle indique 1 173 164 465 octets et le SHA-256 `2618396819aecab4f8b9735bb7734455a40539f4e970632ced7634771eb43182`. Le SHA-256 de l’archive locale et les métadonnées GitHub concordent, et le HEAD anonyme avec redirections a renvoyé HTTP 200. [Actif épinglé](https://github.com/XavBertrand/pseudocraft/releases/tag/model-m2-1fcf13e-aaa003a) · [Manifeste](../../tools/m3b/model-release.json)

Les deux fichiers téléchargés correspondent aux tailles et aux SHA-256 du run. Les 15 entrées du manifeste du ZIP ont été vérifiées et les binaires PE contrôlés en x64. L’extraction NSIS confirme 13 fichiers applicatifs identiques au ZIP, dont l’exécutable, les six DLL et les notices, ainsi que l’installeur WebView2 hors ligne de 294 302 984 octets. Le SHA-256 de l’exécutable commun est `df47e9b1ab59e0fe8f92c09331e442b630104b2766e8a4d0a56b12e3ef4edbd8`. Celui du manifeste `SHA256SUMS` du ZIP est `9423bed54484cffa0bcfd18ac5363642604ac750b7ac81d0a6b96876fd8b6c2a`. Le modèle et le tokenizer sont absents des deux distributions. L’ouverture et l’installation sur VM propre restent des essais utilisateur.

## Audit des chemins de production

| Périmètre | Contrôles relevés |
| --- | --- |
| C01A/B, stockage et révisions | `Store::open_local` sonde DPAPI avant l’ouverture de la base du profil. Les enveloppes lient type, dossier et identifiant de révision ou d’opération. Le schéma versionné et les clés étrangères composites empêchent un pointeur actif inter-dossiers. Les transactions `IMMEDIATE` imposent une tête attendue et l’extension additive du dictionnaire. Le snapshot reconstitue les index d’inversion et les réservations. |
| C01C, publication | `Store::export_txt` relit identité et SHA-256 de la source, contrôle l’aperçu, commet dictionnaire et intention avant de créer le temporaire exclusif et protège celui-ci par DACL Windows. Les transitions contrôlent identité, taille et empreinte. Le renommage par handle sur NTFS exige une cible libre. L’original et les autres fichiers existants sont protégés, y compris face à une collision concurrente. |
| C01C, reprise et erreurs | Le verrou OS sérialise publication et reprise sur une base. La reprise charge la révision attachée à l’export avant toute action fichier. Les preuves concordantes permettent de publier ou de confirmer un renommage. Une intention seule peut être abandonnée. Un temporaire partiel, remplacé ou ambigu exige une intervention. La suppression est bloquée pour une opération active, ambiguë ou illisible. |
| C01D, intégration | Le handler expérimental passe par la sélection native, la génération, le jeton et la révision attendue. La revue et l’aperçu empruntent le service, puis la publication suit exclusivement le protocole C01C. Le chemin historique exige un export du dossier courant en état publié et la révision exacte. Explorer et copie fichier appellent `use_verified_export`. L’ancien helper de publication directe sert au banc comparatif et aucun appel du desktop expérimental ne l’atteint. La démonstration compilée séparément et la prévisualisation Vite utilisent des données synthétiques. |
| Données sensibles | Noms, dictionnaires, chemins et empreintes sont protégés avant leur passage à SQLite. Les tables temporaires SQLite sont en mémoire, avec WAL, synchronisation `EXTRA` et `secure_delete`. L’interface garde revue et réponse dans l’état en mémoire avec WebView2 incognito, sans stockage navigateur explicite. IPC et diagnostics transmettent des codes d’erreur. Le presse-papiers Windows est un transfert explicite avec marqueurs d’exclusion de son historique et de la synchronisation cloud. |

Sources principales de l’audit dans [le service](../../crates/anonym-service/src/storage.rs), [le protocole de publication](../../crates/anonym-service/src/storage/exports/protocol.rs), [l’espace de travail natif](../../apps/desktop/src-tauri/src/experimental/workspace.rs) et [la configuration WebView](../../apps/desktop/src-tauri/tauri.conf.json).

## Vérifications automatisées réussies

| Environnement | Exécution |
| --- | --- |
| Frontend WSL, Node 24 | Compatibilité Tauri, 30 tests Vitest, compilation TypeScript et build Vite de production. |
| Rust headless WSL | `cargo test --locked --offline -p anonym-core -p anonym-service -p gliner-bench --features anonym-core/native,gliner-bench/candidate-a` : 40 tests réussis, avec les cas nécessitant des actifs et les bancs exécutés séparément. |
| GLiNER réel sur WSL | Deux tests `txt_native` et le test réel Unicode de `gliner-bench` en release. ONNX, tokenizer et ORT Linux correspondent aux empreintes épinglées. |
| Rust Windows x64 GNU | 47 tests rejoués sur Windows 11 via les binaires d’intégration C01D, dont 23 moteur, 16 service et 8 desktop. Les quatre tests GLiNER/cache initialement ignorés ont été exécutés avec les actifs locaux réels. Ils incluent la publication durable avec inférence et l’installation puis la réutilisation du cache sans téléchargement. Cela couvre DPAPI sous le même profil, NTFS, la migration v1→v2, les marqueurs en SQLite et auxiliaires, l’isolation, les courses et la reprise par arrêt de processus. |
| Qualité du dépôt | `cargo fmt --all -- --check`, `git diff --check` et Clippy headless sur tous les targets moteur, service et benchmark, avec avertissements bloquants. |

Le harnais du service force les arrêts avant, pendant et après le commit SQLite, à la création du temporaire, pendant et après son écriture, à la transition `ready`, avant et après le renommage, avant le constat final et pendant la reprise. Il vérifie l’idempotence, l’intégrité des originaux et des exports existants, les états terminaux et le refus d’une cible externe même si ses octets sont identiques. [Matrice et tests](../../crates/anonym-service/src/storage/exports/protocol/tests.rs)

## CI, compilation et distribution

- `windows-experimental.yml` se déclenche sur les pushes touchant le desktop, le service, le moteur, leurs verrous, les fixtures et les manifestes/scripts de packaging, ainsi qu’à la demande. Sur `windows-2022`, il sélectionne Rust x64 MSVC, installe npm avec verrou, contrôle Tauri, lance Vitest, Clippy et les tests Rust expérimentaux, compile et lie l’exécutable, vérifie les ressources épinglées, assemble le ZIP et construit Setup depuis le même staging. Les tests marqués `ignore` avec actifs réels ont un résultat séparé ci-dessus.
- `windows.yml` se déclenche manuellement et produit le démonstrateur, avec Setup optionnel. `m2-gliner-bench.yml` se déclenche manuellement, cible MSVC et produit le benchmark headless avec les DLL ORT. Aucun de ces deux workflows ne fournit les packages C01E.
- Le contrôle du workflow est statique pour les déclencheurs et chemins. Le run candidat a réussi le contrôle frontend, Clippy, les tests Rust expérimentaux, la compilation release native MSVC, le contrôle du modèle, l’assemblage validé, la construction NSIS et la publication des deux artefacts. [Workflow expérimental](../../.github/workflows/windows-experimental.yml) · [Run candidat](https://github.com/XavBertrand/pseudocraft/actions/runs/46602085465)

## Performances

| Mesure | C01E et références antérieures | Comparaison au poste 8 Gio |
| --- | --- | --- |
| Démarrage hors modèle | C01D GNU, quatre relevés sur poste de développement, fenêtre 0,37 à 1,60 s, création accessible 0,69 à 1,83 s. | Les relevés sont compatibles avec la cible d’environ 2 s. À mesurer sur le candidat MSVC et le poste de référence. |
| Stockage | C01E WSL release, pour 100 / 1 000 / 5 000 correspondances, ouverture 14,52 / 15,84 / 27,63 ms et commit 15,11 / 18,30 / 32,76 ms. C01E Windows GNU release avec DPAPI, ouverture 7,89 / 10,93 / 43,59 ms et commit 5,05 / 8,26 / 73,04 ms. | SQLite et DPAPI s’ajoutent au parcours de restauration desktop. Les mesures ne couvrent que deux révisions par base. Le démarrage parcourt les écritures du journal pour détecter les états discordants. Mesurer aussi la croissance sur un historique fourni. |
| Restauration | C01E WSL release, dix clés en 30 à 140 µs, après chargement du dictionnaire. C01E Windows DPAPI, 27 à 69 µs. | La cible d’environ 100 ms concerne le trajet complet, chargement, IPC et rendu compris. |
| Publication d’un TXT de 270 041 octets | C01E WSL, médiane 96,41 ms pour le protocole durable contre 24,92 ms pour l’ancien helper. C01E Windows DPAPI, 46,11 contre 24,86 ms, soit 21,25 ms d’écart. Pic du banc durable de 18,56 Mio de working set. Mesures hors inférence et interface. | Comparer au trajet réel sur poste 8 Gio. Les protecteurs et les volumes Windows et WSL diffèrent. |
| GLiNER CPU et mémoire | M2 Windows hors ligne, initialisation 2,16 s, médiane chaude 49,60 ms, pic 1 885,51 Mio pour le processus headless. C01D relevait 351 à 369 Mio pour l’arbre desktop avant chargement du modèle. | Le modèle headless approche déjà l’objectif de 2 Go. Les pics ont été mesurés séparément et leur somme ne mesure pas le working set de l’arbre. Le pic intégré et la pression mémoire sur 8 Gio restent à mesurer. |

Les bancs C01E ont utilisé `benchmark_storage` et les deux modes `benchmark_durable_txt` avec `--release --ignored --nocapture`. Les anciens résultats Windows C01C, à 45,87 ms pour le protocole durable, sont du même ordre. Le poste de développement dispose d’environ 64 Gio côté Windows et de 31 Gio visibles sous WSL. Les chiffres historiques proviennent des [mesures C01](C01-tasks.md#mesures), des [relevés desktop C01D](C01-tasks.md#résultats-c01d-sur-le-poste-de-développement) et du [banc M2 hors ligne](../benchmarks/results/direct-windows-offline.json). Les cibles sont définies dans [le guide de développement](../development.md#provisional-performance-objectives).

## Anomalies, vérifications bloquées et limites résiduelles

- La procédure M4 décrivait encore le remplacement d’une cible et le reset de session en mémoire. Les consignes actuelles pointent vers le parcours durable. L’audit du chemin expérimental et les suites rejouées n’ont révélé aucun correctif de code à appliquer à ce stade.
- La suite Rust workspace lancée directement sous WSL s’arrête sur les dépendances natives graphiques GLib, GTK et apparentées. Les exécutions headless WSL et natives Windows couvrent les périmètres correspondants.
- La récupération peut conserver un TXT temporaire contenant des passages laissés en clair par la revue. Sa DACL protège le fichier de travail. Un état `attention` garde les preuves et bloque la suppression. La résolution depuis l’interface et le remplacement d’une cible existante restent hors du parcours C01/M4.
- DPAPI est lié au compte et à son profil. Les sauvegardes, dumps, pagefile, caches système et SSD gardent leurs propres propriétés. Les tests d’arrêt de processus couvrent les frontières logicielles. Aucun essai dédié de remplacement concurrent d’un répertoire ancêtre n’a été exécuté en C01E. Le protocole épingle les répertoires cibles ouverts sans partage de suppression. La durabilité après perte d’alimentation dépend du stockage.
- La détection peut manquer une donnée personnelle. L’inversion associe des clés exactes au dictionnaire choisi. Le profil de release couvre le TXT UTF-8 d’au plus 1 Mio sur chemin local pris en charge, avec destination libre sur NTFS fixe non synchronisé.

## Validations manuelles restantes

Appliquer la [checklist numérotée](C01E-validation.md) sur les deux distributions, puis joindre les résultats. Les points ouverts comprennent le parcours GUI natif, le redémarrage de Windows, l’installation et la mise à jour en VM propre, la reprise visible par l’utilisateur, l’essai DPAPI sous un second compte, les ACL et traces WebView2 effectives, l’observation des processus et du réseau, et les mesures intégrées sur 8 Gio.
