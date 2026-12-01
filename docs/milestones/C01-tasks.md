# C01 — Dossiers durables (ancien M5)

C01A et C01B livrent la persistance et la restauration historique dans le service headless. C01C doit relier ces révisions aux exports, et C01D doit exposer le parcours dans l’application Windows. Le gate M4 et l’acceptation C01 du package restent ouverts.

## Schéma SQLite v1

| Table | Colonnes et contraintes |
| --- | --- |
| `cases` | Identifiant stable de 128 bits issu du générateur système, révision active, bloc protégé. La clé étrangère composite lie ce pointeur à une révision du même dossier. Un dossier présent est actif au sens du stockage, même si aucune fenêtre ne l’a ouvert. La suppression retire la ligne. |
| `revisions` | Clé composite dossier/révision, prédécesseur dans le même dossier, bloc protégé. Une racine et un successeur au plus par révision. SQLite interdit les modifications ainsi que la suppression d’une révision isolée. La suppression du dossier retire sa chaîne en cascade. |

La migration initiale crée les tables et leurs contraintes dans une transaction. `application_id` identifie PseudoCraft et `user_version` porte la version du schéma. L’ouverture refuse une base étrangère, un schéma futur et une base non vide dont la version est absente. Il n’existe aucune base de dossiers M4 à convertir. Pour chaque évolution, ajouter une migration transactionnelle partant d’une version connue et tester l’ouverture d’une copie des anciennes versions. L’enveloppe, le snapshot et la version métier du moteur sont versionnés indépendamment.

## Classification et protection

| Surface | Protection |
| --- | --- |
| Nom du dossier et dates de création, modification et dernière utilisation | Bloc DPAPI par dossier. |
| Date, moteur, prédécesseur et empreinte SHA-256 de la révision | Bloc DPAPI par révision. La référence au prédécesseur est dupliquée en clair pour l’intégrité relationnelle et contrôlée au chargement. |
| Graine, décalage calendaire, catégories, valeurs originales, pseudonymes, variantes et bases canoniques des noms | Dans le snapshot protégé de la révision. |
| Identifiants aléatoires, liens entre lignes, version du schéma et existence du dossier | En clair pour les clés étrangères, la sélection et les migrations. La structure, le nombre de lignes et la taille des blocs restent observables. |
| Noms/chemins de documents, empreintes de fichiers, notes et métadonnées documentaires | À stocker sous DPAPI lors de C01C. |
| Documents complets et texte provenant du presse-papiers | Aucun champ dans le référentiel. |

`Store::open_local` utilise le dossier connu LocalAppData du profil Windows et crée `PseudoCraft/Cases/cases.sqlite3`. Les fichiers héritent des permissions du profil. Vérifier les ACL effectives lors de la qualification, notamment sur les postes administrés. Le code rejette les points de réanalyse sur les répertoires applicatifs inspectés et les fichiers SQLite connus. DPAPI utilise le compte courant et interdit les invites. Le faux protecteur est compilé seulement dans les tests Rust. Le service renvoie une erreur explicite si la protection native est indisponible.

Les noms, dates et dictionnaires sont protégés avant de traverser l’API SQL. L’enveloppe lie le bloc au type de ligne, au dossier, à la révision et à la version. Le référentiel ne transmet que des codes d’erreur lors d’un échec. Aucun index ne contient de champ textuel métier. SQLite ouvre les nouvelles bases en mode journal de rollback, avec clés étrangères actives, synchronisation `FULL`, tables temporaires en mémoire et `secure_delete`. Le test de confidentialité inspecte la base et la présence réelle du journal, puis du WAL et du SHM dans une seconde exécution. Le service n’accède ni au WebView ni au réseau.

Une copie cohérente hors application contient des blocs protégés et reste liée aux clés DPAPI du profil. Un changement de compte, une réinstallation de Windows, la perte du profil ou un changement d’ordinateur peuvent rendre la copie illisible. La suppression est logique et limite les résidus dans les pages SQLite. Des copies présentes dans les journaux antérieurs, sauvegardes, snapshots de volume ou blocs SSD peuvent subsister. Les fichiers utilisateur restent hors de l’opération de suppression. Les valeurs déchiffrées existent en mémoire du processus. Les buffers de sérialisation et de déchiffrement sont effacés à la libération dans la mesure permise par leur abstraction. Les structures métier, le pagefile et les dumps restent dans le périmètre de confiance du compte Windows. [Protection DPAPI utilisateur](https://learn.microsoft.com/en-us/windows/win32/api/dpapi/nf-dpapi-cryptprotectdata)

## Révisions, conflits et restauration

Un dossier débute avec une graine aléatoire et un dictionnaire vide. Au chargement d’une révision, le moteur vérifie l’empreinte et reconstruit les tables d’inversion, les réservations de noms, les réservations de patronymes et le matcher exact. La graine, le décalage de date et les bases d’identité conservent le comportement déterministe. Une liste de dossiers ne charge que leurs métadonnées protégées. La révision active et une révision historique sont chargées à la demande.

La transaction `IMMEDIATE` verrouille l’écriture pendant la vérification de la révision attendue, l’insertion d’une révision additive et l’avancement du pointeur. Le service refuse une révision obsolète ou une modification d’une allocation antérieure. La transaction entière est annulée en cas d’échec. Sans modification du dictionnaire, le même identifiant de révision est rendu. Une contention au-delà du délai SQLite remonte comme erreur distincte. La suite prouve la reprise d’une transaction SQLite interrompue en lançant un second processus qui quitte pendant l’écriture.

Pour une réponse issue d’un document connu, sélectionner sa révision exacte. Des révisions additives préservent les clés exactes, mais un pseudonyme plus long ajouté à une révision suivante peut changer le résultat de la règle de correspondance la plus longue dans un texte libre. Les révisions historiques conservent cette sémantique. La restauration garde les règles d’alias corroborés du moteur dans chaque document. Une correction qui remplacerait une correspondance déjà validée est refusée par le service.

## Frontière des exports

Le parcours desktop actuel continue d’utiliser les révisions en mémoire. C01C doit persister ensemble la révision vérifiée, le document et l’intention d’export, puis utiliser le mécanisme de publication TXT et ses contrôles natifs. L’intention doit rester récupérable sur un arrêt entre le commit SQLite et la confirmation de la publication. La récupération devra vérifier l’identité et les octets, signaler une preuve insuffisante et préserver les fichiers externes. La suppression d’un dossier et la publication devront être coordonnées entre instances avant le branchement de l’interface. [Protocole C00](../security-policy.md#dossiers-et-frontière-transactionnelle)

`rusqlite` 0.40.2 embarque SQLite 3.53.2 via `libsqlite3-sys` et garde le minimum Rust déclaré. `windows-sys` donne accès à DPAPI, `dirs` au dossier connu Windows et `zeroize` efface les buffers sensibles contrôlés. Les helpers de sérialisation, de SHA-256 et d’aléa utilisent les dépendances déjà présentes dans le workspace. `craft-sqlite` inspecte les pages SQLite. `craft-atomic` ne couvre pas la cohérence entre le système de fichiers et SQLite. Les garanties des contrôles de publication existants seront conservées dans C01C. [Audit Craft](../craft-ecosystem-audit.md)

## Vérification

Démarrer les tests headless Windows avec `cargo test --locked -p anonym-service --target x86_64-pc-windows-msvc`. Le test Windows natif traite une entrée synthétique, écrit une fixture TXT pseudonymisée et vérifie la déprotection dans un nouveau processus. Il vérifie également le refus après corruption. L’exécution de ce test n’appelle aucun service distant. Les contrôles de publication TXT et la validation complète du package offline requièrent C01C–C01D.

| Vérification exécutée | Résultat |
| --- | --- |
| WSL, tests verrouillés core et service | 26 réussis. Banc de mesure exécuté séparément. |
| WSL, tests avec `anonym-core/native` | 28 réussis. Deux tests GLiNER avec modèle et runtime épinglés ignorés faute d’actifs provisionnés. |
| WSL, formatage et Clippy | Succès avec et sans le feature natif. Vérification croisée du service et des tests MSVC sans édition de liens. |
| Windows 10.0.26300.10075, service compilé en release x64 GNU puis exécuté sur Windows | 7 réussis, dont DPAPI après arrêt du processus, corruption et analyse des auxiliaires SQLite avec DPAPI réel. Banc Windows exécuté séparément. |
| Frontend | Compatibilité Tauri, 29 tests et build TypeScript/Vite réussis. |
| Desktop Rust dans WSL | Bloqué à la compilation par l’absence des bibliothèques de développement GDK/GLib. |

CI MSVC intégrée au workflow expérimental, exécution GitHub sur ce changement encore ouverte. Validation avec un deuxième compte Windows, package hors ligne et acceptation manuelle encore ouvertes.

### Checklist manuelle Windows après l’intégration desktop

1. Sur Windows 11 x64 avec un compte standard, noter le commit et les SHA-256 du ZIP et de l’installateur. Préparer WebView2 et un cache GLiNER vérifié, puis couper le réseau.
2. Sur un profil de test, vérifier la liste des dossiers avec le modèle indisponible. Avec les actifs présents, créer deux dossiers synthétiques, renommer le premier, traiter un TXT avec revue et l’exporter à côté du fichier original. Vérifier le hachage du fichier original et garder les deux sorties attendues pour la suite.
3. Fermer l’application entièrement puis redémarrer Windows. Rouvrir le premier dossier. Vérifier la révision sélectionnée et restaurer une réponse synthétique ancienne. Traiter un deuxième TXT réutilisant des entités et vérifier que les pseudonymes existants restent stables. Vérifier la restauration historique puis l’isolation depuis le deuxième dossier.
4. Avec le banc d’injection de fautes C01C, interrompre aux frontières SQLite et filesystem. Vérifier les états après deux relances. Refaire le contrôle avec un fichier final manquant, modifié ou préexistant. Comparer les hashes des sources et des exports historiques.
5. Contrôler les permissions sous LocalAppData et les marqueurs synthétiques dans la base, ses auxiliaires et les données WebView2. Avec une copie isolée de la base arrêtée et un autre compte standard sur la même machine, donner uniquement à ce second compte accès à cette copie et vérifier que le déchiffrement échoue. Contrôler aussi le refus d’une copie corrompue.
6. Annuler une demande de suppression, puis confirmer la suppression d’un dossier synthétique. Vérifier la disparition de son historique, l’impossibilité de restaurer avec ce dossier et l’intégrité de tous les TXT. Rejouer le parcours pour le ZIP et l’installateur.

### Mesures

`cargo test --locked --release -p anonym-service benchmark_storage -- --ignored --nocapture` mesure cinq dossiers neufs par taille, avec médiane par opération. Dix pseudonymes composent la réponse restaurée. Le scénario couvre une révision vide et une révision peuplée par base. La mesure de mémoire prend le RSS maximal du binaire de test hors compilation. Le protecteur portable reproduit le passage de buffers et l’intégrité de test. Le binaire Windows utilise DPAPI pour le même banc.

La durée d’export TXT avec publication et le pic mémoire du processus complet avec GLiNER et WebView2 sont à mesurer en C01E.

| Environnement | Correspondances | Création (ms) | Commit (ms) | Chargement (ms) | Restauration (µs) | Base (Kio) |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| WSL | 100 | 14,78 | 14,12 | 12,83 | 26 | 40 |
| WSL | 1 000 | 13,52 | 16,32 | 15,38 | 38 | 140 |
| WSL | 5 000 | 17,67 | 28,87 | 24,27 | 117 | 600 |
| Windows DPAPI | 100 | 7,63 | 9,69 | 10,21 | 31 | 40 |
| Windows DPAPI | 1 000 | 7,13 | 22,08 | 15,06 | 39 | 148 |
| Windows DPAPI | 5 000 | 7,35 | 79,70 | 44,57 | 119 | 600 |

Poste de développement Intel Core i5-14600KF, Rust 1.100.1, SQLite 3.53.2 embarqué. Pic du banc headless de 24,9 Mio de RSS sous WSL et 28,7 Mio de working set échantillonné toutes les 20 ms sous Windows. Séries locales sans modèle, sans UI et sans publication filesystem. Chaque révision stocke un snapshot entier. La croissance avec de nombreuses révisions et le coût mémoire du chargement méritent une mesure intégrée en C01E.
