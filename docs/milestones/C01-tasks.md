# C01 — Dossiers durables (ancien M5)

Le service headless conserve les dossiers et les révisions historiques depuis C01A/B. C01C ajoute l’historique documentaire, la publication durable du TXT et la réconciliation après interruption. C01D expose ce parcours dans l’application Windows. Le gate M4 et l’acceptation C01 du package restent ouverts.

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
| Noms/chemins de documents, empreintes de fichiers, notes et métadonnées documentaires | Sous DPAPI avec les preuves de publication depuis le schéma v2. |
| Documents complets et texte provenant du presse-papiers | Aucun champ dans le référentiel. |

`Store::open_local` utilise le dossier connu LocalAppData du profil Windows et crée `PseudoCraft/Cases/cases.sqlite3`. Les fichiers héritent des permissions du profil. Vérifier les ACL effectives lors de la qualification, notamment sur les postes administrés. Le code rejette les points de réanalyse sur les répertoires applicatifs inspectés et les fichiers SQLite connus. DPAPI utilise le compte courant et interdit les invites. Le faux protecteur est compilé seulement dans les tests Rust. Le service renvoie une erreur explicite si la protection native est indisponible.

Les noms, dates et dictionnaires sont protégés avant de traverser l’API SQL. L’enveloppe lie le bloc au type de ligne, au dossier, à la révision et à la version. Le référentiel ne transmet que des codes d’erreur lors d’un échec. Aucun index ne contient de champ textuel métier. Le service Windows impose WAL et la synchronisation `EXTRA` (équivalente à `FULL` en WAL). Les clés étrangères et `secure_delete` restent actifs et les tables temporaires restent en mémoire. Le test de confidentialité inspecte la base et la présence réelle du journal, puis du WAL et du SHM dans une seconde exécution. Le service n’accède ni au WebView ni au réseau.

Une copie cohérente hors application contient des blocs protégés et reste liée aux clés DPAPI du profil. Un changement de compte, une réinstallation de Windows, la perte du profil ou un changement d’ordinateur peuvent rendre la copie illisible. La suppression est logique et limite les résidus dans les pages SQLite. Des copies présentes dans les journaux antérieurs, sauvegardes, snapshots de volume ou blocs SSD peuvent subsister. Les fichiers utilisateur restent hors de l’opération de suppression. Les valeurs déchiffrées existent en mémoire du processus. Les buffers de sérialisation et de déchiffrement sont effacés à la libération dans la mesure permise par leur abstraction. Les structures métier, le pagefile et les dumps restent dans le périmètre de confiance du compte Windows. [Protection DPAPI utilisateur](https://learn.microsoft.com/en-us/windows/win32/api/dpapi/nf-dpapi-cryptprotectdata)

## Révisions, conflits et restauration

Un dossier débute avec une graine aléatoire et un dictionnaire vide. Au chargement d’une révision, le moteur vérifie l’empreinte et reconstruit les tables d’inversion, les réservations de noms, les réservations de patronymes et le matcher exact. La graine, le décalage de date et les bases d’identité conservent le comportement déterministe. Une liste de dossiers ne charge que leurs métadonnées protégées. La révision active et une révision historique sont chargées à la demande.

La transaction `IMMEDIATE` verrouille l’écriture pendant la vérification de la révision attendue, l’insertion d’une révision additive et l’avancement du pointeur. Le service refuse une révision obsolète ou une modification d’une allocation antérieure. La transaction entière est annulée en cas d’échec. Sans modification du dictionnaire, le même identifiant de révision est rendu. Une contention au-delà du délai SQLite remonte comme erreur distincte. La suite prouve la reprise d’une transaction SQLite interrompue en lançant un second processus qui quitte pendant l’écriture.

Pour une réponse issue d’un document connu, sélectionner sa révision exacte. Des révisions additives préservent les clés exactes, mais un pseudonyme plus long ajouté à une révision suivante peut changer le résultat de la règle de correspondance la plus longue dans un texte libre. Les révisions historiques conservent cette sémantique. La restauration garde les règles d’alias corroborés du moteur dans chaque document. Une correction qui remplacerait une correspondance déjà validée est refusée par le service.

## Schéma SQLite v2 et journal d’export

| Table | Colonnes et contraintes |
| --- | --- |
| `documents` | Identifiant opaque du document, référence composite dossier/révision et bloc DPAPI v1. Le bloc contient format, noms et chemins source/destination, SHA-256 et tailles des fichiers, instant de traitement, versions de l’adaptateur et du moteur, statistiques et lien vers l’opération. |
| `exports` | Identifiant opaque de l’opération, document unique, état indexé et bloc DPAPI v1. Le bloc lie document, révision, état, identité source, identité du répertoire cible et, dès sa création, identité du fichier temporaire. Le chemin temporaire dérive du répertoire cible protégé et de l’identifiant d’opération. Le statut documentaire est lu dans cette table. |

À l’ouverture, une transaction `IMMEDIATE` contrôle `application_id` et migre v1 → v2 par DDL explicite, puis met à jour `user_version`. Les bases neuves appliquent les deux scripts dans la même transaction. Le test part du DDL v1 avec un dossier et relit sa révision après migration. Un conflit DDL annule aussi les créations précédentes et conserve `user_version = 1`. Les tables ajoutées acceptent des métadonnées indépendantes du format. Les enveloppes authentifiées contrôlent les liens avec le dossier, la révision, le document et l’opération ainsi que la concordance de l’état SQLite.

| État | Condition et transitions |
| --- | --- |
| `pending` | Révision, métadonnées et intention commises. L’identité du temporaire est ajoutée dans cet état avant la première écriture. Peut devenir `ready`, `aborted` ou `attention`. |
| `ready` | Le temporaire identifié a été synchronisé, relu et vérifié par taille et SHA-256. Peut devenir `published` ou `attention`. |
| `published` | L’entrée finale a été rouverte, son identité et ses octets vérifiés, et le constat commis. `verify_export` vérifie séparément sa disponibilité actuelle. |
| `aborted` | Une intention `pending` a été retrouvée sans cible ni temporaire. La révision et les métadonnées sont conservées. |
| `attention` | Les preuves ou l’accès aux fichiers requièrent une intervention. La reprise et la suppression du dossier sont bloquées pour cette opération. |

## Publication durable du TXT

1. `inspect_txt` lit le TXT sous les contrôles du parcours natif, exécute la détection obligatoire et ouvre une revue liée à l’empreinte source. `Store::export_txt` relit la source, contrôle identité et empreinte, applique les spans revus au dictionnaire attendu et vérifie l’inverse avec le moteur existant. Une sortie doit contenir au moins une substitution.
2. Le service prend le verrou OS de la base, tient ouverts les répertoires de destination et un handle de lecture de la source, puis vérifie que la cible est libre. En `IMMEDIATE`, il revalide la tête, écrit ou réutilise la révision, crée le document et journalise `pending`. La transaction SQLite est commise avant de créer le temporaire.
3. Il crée exclusivement `.pseudocraft-<identifiant>.tmp` dans le répertoire cible, sous une DACL protégée propriétaire/SYSTEM. Il enregistre l’identité du fichier avant d’écrire. Il écrit l’artefact, demande le vidage, puis vérifie la taille et le SHA-256 sur un handle de lecture distinct et commet `ready`.
4. Sur NTFS local, `SetFileInformationByHandle(FileRenameInfo)` renomme le fichier ouvert avec `ReplaceIfExists = FALSE`. La vérification atomique d’absence vaut aussi en cas de course avec un autre programme ou une autre base. Le service demande le vidage du fichier après renommage, rouvre la destination, vérifie volume, identifiant de fichier, date de création, taille et empreinte, puis commet `published` pendant que le handle final empêche les modifications et le renommage ordinaires. La DACL suit le fichier renommé. [Renommage par handle et règles de partage Windows](https://learn.microsoft.com/en-us/windows/win32/api/winbase/ns-winbase-file_rename_info)

Le desktop C01D publie exclusivement via `Store::export_txt`. Le parcours M4 antérieur proposait le remplacement confirmé d’un TXT existant. C01D exige une destination libre sur NTFS local. Cette restriction couvre aussi une arrivée concurrente à la destination. Le dialogue natif sélectionne un dossier et le nom modifiable est saisi dans l’interface.

`rusqlite` 0.40.2 embarque SQLite 3.53.2. `windows-sys` donne accès à DPAPI et aux contrôles de publication. Les blocs de sérialisation sensibles utilisent `zeroize`. Le protocole garde la frontière entre SQLite et la publication native décrite dans l’audit Craft. [Audit Craft](../craft-ecosystem-audit.md)

### Reprise et concurrence

- `recover_exports` prend le même verrou OS et relit les enveloppes. Une transaction SQLite interrompue est annulée par SQLite. Chaque reprise vérifie la révision exacte enregistrée avant toute action sur les fichiers. Une tête ultérieure ne change pas cette association. Une nouvelle demande fondée sur une ancienne tête est refusée.
- Une cible présente peut confirmer une opération `ready` seulement si son identité et ses octets concordent et que le nom temporaire a disparu. Si la cible est absente et le temporaire valide, la reprise vérifie aussi la source, synchronise et commet `ready` si nécessaire, puis tente le même renommage sans écrasement. Une cible externe est refusée même si elle contient des octets identiques.
- Un temporaire vide sans identité enregistrée, partiel ou remplacé, une cible `ready` disparue, un répertoire substitué ou une cible modifiée mènent à `attention`. Un bloc ou une révision corrompus produisent une erreur typée par opération et la reprise continue pour les autres opérations. Aucun nettoyage automatique des fichiers restants ni élagage des révisions. Une suppression explicitement confirmée du dossier reste possible pour des historiques terminaux et lisibles, et supprime la capacité de restauration de ses exports.
- Le verrou est un fichier vide adjacent à la base, ouvert sans partage sous Windows. Le même chemin canonique de base doit être utilisé par toutes les instances. Le système libère le handle à la fin du processus. Le verrou couvre export et reprise, et un deuxième export reçoit `Busy` même depuis un autre dossier de la même base. La détection se fait hors de cette section. Les autres écritures SQLite sont possibles entre les transactions courtes. L’avancement du dictionnaire est bloqué pour un dossier `pending` ou `ready`. La suppression contrôle aussi les opérations en `attention` et l’intégrité du journal dans sa transaction.
- Les chemins, les empreintes, les identités de fichiers et les statistiques sont protégés avant de traverser l’API SQL. Le temporaire est l’artefact TXT destiné à publication, conservé dans le périmètre ACL du compte. Il peut contenir du texte conservé par la revue ou de la PII que la détection a manquée. La DACL restreint l’accès au fichier de travail et les supports de stockage gardent leur propre politique de chiffrement. Le service ne journalise pas le texte et n’écrit pas de copie intermédiaire de la source.

### Durabilité et limites

Une publication ordinaire survient après le retour du commit SQLite synchronisé. SQLite et NTFS ont des points de commit distincts. La récupération exige des preuves des deux côtés avant de confirmer l’export. Le mode WAL avec synchronisation équivalente à `FULL` demande un vidage au commit. Sous Windows, cela évite de faire dépendre chaque commit de la suppression d’un journal de rollback, car le VFS Win32 de SQLite n’implémente pas le paramètre de synchronisation du répertoire de cette suppression. Le TMP utilise `FILE_FLAG_WRITE_THROUGH` et des demandes explicites de vidage des données. L’ordre observé lors d’arrêts de processus ne constitue pas un essai d’arrachement secteur. La persistance après une coupure dépend du volume, des caches, du contrôleur et du matériel. Une perte physique, une restauration SQLite plus ancienne que les exports, la perte des clés DPAPI ou la manipulation de la base par le même compte peuvent empêcher la restauration. Les points de réanalyse sont refusés lors des contrôles de chemin. Les disques amovibles, redirections et politiques de sécurité d’entreprise restent à qualifier. [SQLite synchronous](https://sqlite.org/pragma.html#pragma_synchronous) · [SQLite WAL](https://www.sqlite.org/wal.html) · [Flags et partage Windows](https://learn.microsoft.com/en-us/windows/win32/api/fileapi/nf-fileapi-createfilew)

### Checklist d’intégration C01D

1. Ouvrir un `Store` natif au démarrage et déclencher `recover_exports` avant de proposer un export ou une suppression. Afficher `Busy`, puis permettre une nouvelle tentative lorsque l’autre instance a terminé.
2. Porter la revue vers `inspect_txt` et `export_txt`. Lier la sélection au dossier, à sa tête et au brouillon opaque. En cas de conflit, rafraîchir la tête et demander une nouvelle validation de la revue.
3. Prévenir avant l’export si le chemin existe, proposer un nouveau nom, puis traiter aussi une collision apparue pendant la publication. Utiliser uniquement un résultat `published` et passer par `use_verified_export` pour ouvrir Explorer ou préparer le presse-papiers avec le handle vérifié.
4. Alimenter l’historique via `list_exports` et `export_record`, restaurer via la révision exacte, et garder chemins, texte et empreintes hors du stockage WebView et des diagnostics.
5. Présenter les opérations `attention` et les erreurs de corruption avec leurs identifiants. Expliquer les limites de réexécution et les conséquences de la suppression d’un dossier. Maintenir les révisions tant que l’opération reste ambiguë.
6. Rejouer la checklist Windows et la qualification offline sur le ZIP et l’installateur. Contrôler les ACL sur un compte standard et l’isolation avec un second compte.

## Vérification

Démarrer les tests headless Windows avec `cargo test --locked -p anonym-service --target x86_64-pc-windows-msvc`. Le test Windows natif traite une entrée synthétique, écrit une fixture TXT pseudonymisée et vérifie la déprotection dans un nouveau processus. Il vérifie également le refus après corruption. L’exécution de ce test n’appelle aucun service distant. Les contrôles de publication TXT headless sont décrits ci-dessous. La validation du package offline reste à faire après C01D.

| Vérification exécutée | Résultat |
| --- | --- |
| WSL, tests verrouillés core et service | 26 réussis. Banc de mesure exécuté séparément. |
| WSL, tests avec `anonym-core/native` | 28 réussis. Deux tests GLiNER avec modèle et runtime épinglés ignorés faute d’actifs provisionnés. |
| WSL, formatage et Clippy | Succès avec et sans le feature natif. Vérification croisée du service et des tests MSVC sans édition de liens. |
| Windows 10.0.26300.10075, service compilé en release x64 GNU puis exécuté sur Windows | 7 réussis, dont DPAPI après arrêt du processus, corruption et analyse des auxiliaires SQLite avec DPAPI réel. Banc Windows exécuté séparément. |
| Frontend | Compatibilité Tauri, 29 tests et build TypeScript/Vite réussis. |
| Desktop Rust dans WSL | Bloqué à la compilation par l’absence des bibliothèques de développement GDK/GLib. |

Ces résultats sont ceux de C01A/B. La CI MSVC est intégrée au workflow expérimental. Validation avec un deuxième compte Windows, package hors ligne et acceptation manuelle encore ouvertes.

### Checklist manuelle Windows après l’intégration desktop

1. Sur Windows 11 x64 avec un compte standard, noter le commit et les SHA-256 du ZIP et de l’installateur. Préparer WebView2 et un cache GLiNER vérifié, puis couper le réseau.
2. Sur un profil de test, vérifier la liste des dossiers avec le modèle indisponible. Avec les actifs présents, créer deux dossiers synthétiques, renommer le premier, traiter un TXT avec revue et l’exporter à côté du fichier original. Vérifier le hachage du fichier original et garder les deux sorties attendues pour la suite.
3. Fermer l’application entièrement puis redémarrer Windows. Rouvrir le premier dossier. Vérifier la révision sélectionnée et restaurer une réponse synthétique ancienne. Traiter un deuxième TXT réutilisant des entités et vérifier que les pseudonymes existants restent stables. Vérifier la restauration historique puis l’isolation depuis le deuxième dossier.
4. Avec le banc d’injection de fautes C01C, interrompre aux frontières SQLite et filesystem. Vérifier les états après deux relances. Refaire le contrôle avec un fichier final manquant, modifié ou préexistant. Comparer les hashes des sources et des exports historiques.
5. Contrôler les permissions sous LocalAppData et les marqueurs synthétiques dans la base, ses auxiliaires et les données WebView2. Avec une copie isolée de la base arrêtée et un autre compte standard sur la même machine, donner uniquement à ce second compte accès à cette copie et vérifier que le déchiffrement échoue. Contrôler aussi le refus d’une copie corrompue.
6. Annuler une demande de suppression, puis confirmer la suppression d’un dossier synthétique. Vérifier la disparition de son historique, l’impossibilité de restaurer avec ce dossier et l’intégrité de tous les TXT. Rejouer le parcours pour le ZIP et l’installateur.

### Mesures

`cargo test --locked --release -p anonym-service benchmark_storage -- --ignored --nocapture` mesure cinq dossiers neufs par taille, avec médiane par opération. Dix pseudonymes composent la réponse restaurée. Le scénario couvre une révision vide et une révision peuplée par base. La mesure de mémoire prend le RSS maximal du binaire de test hors compilation. Le protecteur portable reproduit le passage de buffers et l’intégrité de test. Le binaire Windows utilise DPAPI pour le même banc.

Les mesures de publication headless C01C figurent ci-dessous. Le pic mémoire avec GLiNER et WebView2 relève de C01E.

| Environnement | Correspondances | Création (ms) | Commit (ms) | Chargement (ms) | Restauration (µs) | Base (Kio) |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| WSL | 100 | 14,78 | 14,12 | 12,83 | 26 | 40 |
| WSL | 1 000 | 13,52 | 16,32 | 15,38 | 38 | 140 |
| WSL | 5 000 | 17,67 | 28,87 | 24,27 | 117 | 600 |
| Windows DPAPI | 100 | 7,63 | 9,69 | 10,21 | 31 | 40 |
| Windows DPAPI | 1 000 | 7,13 | 22,08 | 15,06 | 39 | 148 |
| Windows DPAPI | 5 000 | 7,35 | 79,70 | 44,57 | 119 | 600 |

Poste de développement Intel Core i5-14600KF, Rust 1.100.1, SQLite 3.53.2 embarqué. Pic du banc headless de 24,9 Mio de RSS sous WSL et 28,7 Mio de working set échantillonné toutes les 20 ms sous Windows. Séries locales sans modèle, sans UI et sans publication filesystem. Chaque révision stocke un snapshot entier. La croissance avec de nombreuses révisions et le coût mémoire du chargement méritent une mesure intégrée en C01E.

## Résultats C01C

| Vérification | Résultat |
| --- | --- |
| WSL, tests verrouillés moteur et service | 35 réussis sans feature natif, 37 avec `anonym-core/native`. Les deux cas GLiNER initialement ignorés ont été exécutés séparément avec le modèle épinglé et ONNX Runtime 1.24.3 vérifié. Les trois tests natifs du fichier `txt_native` ont réussi. |
| Windows 10.0.26300.10075, binaire x64 GNU exécuté sur Windows | 16 tests du service réussis. DPAPI utilisateur courant, réel NTFS, migration et reprise WAL, contrôles d’identité, corruption, analyse des auxiliaires, arrêt de processus et courses de destination exercés. Deux bancs de mesure sont exclus de ce décompte. |
| Clippy et formatage | Clippy WSL avec et sans le feature natif, `cargo fmt --all -- --check` et `git diff --check` réussis. Clippy croisé ciblant MSVC pour le service avec une archive SQLite GNU fournie à la place du compilateur C, sans édition de liens. |
| Desktop et frontend | 11 tests Rust desktop x64 GNU ont réussi sur Windows, dont les deux cas avec actifs épinglés exécutés séparément. `check:tauri`, 29 tests frontend et build TypeScript/Vite réussis. |
| CI MSVC | Le workflow expérimental inclut `anonym-service` dans Clippy et les tests natifs. L’exécution GitHub du commit C01C et la qualification de l’installateur et du ZIP restent ouvertes. |

Le banc d’interruption termine un processus indépendant avant et pendant le commit, après le commit, après la création du temporaire, pendant et après l’écriture, après `ready`, avant et après le renommage, avant le constat final et pendant la reprise. Avant le commit, il ne reste aucune opération. Après le commit sans temporaire, elle devient `aborted`. Après création sans preuve ou lors d’une écriture partielle, elle devient `attention`. À partir d’un temporaire complet dont l’identité est enregistrée, elle devient `published` si les preuves concordent. Les tests relancent la reprise, vérifient les sources, les exports antérieurs et leurs révisions et refusent les cibles externes même si leur SHA-256 est correct. Une autre série contrôle une cible disparue ou modifiée, une source modifiée et des blocs SQLite corrompus.

### Mesure du protocole

Mesures en release sur Intel Core i5-14600KF, Rust 1.100.1, TXT synthétique de 270 041 octets, 15 essais par parcours, une substitution et un nouveau dossier par export durable. Le temps couvre lecture, revue synthétique, réécriture, vérifications et publication. Il exclut la création du dossier, l’inférence GLiNER et WebView2. Les modes sont lancés dans des processus distincts via `PC_C01C_BENCHMARK=legacy` et `PC_C01C_BENCHMARK=durable`, sur le banc `benchmark_durable_txt`.

| Environnement | Parcours | Médiane (ms) | SQLite fermé après 15 exports (Kio) | Pic mémoire (Mio) |
| --- | --- | ---: | ---: | ---: |
| WSL | Historique | 28,90 | 0 | 11,75 RSS |
| WSL | Durable, protecteur de test | 101,70 | 116 | 13,77 RSS |
| Windows natif | Historique | 25,71 | 0 | 15,93 working set |
| Windows natif | Durable, DPAPI et WAL | 45,87 | 136 | 18,53 working set |

Sur Windows, le WAL et le SHM occupaient aussi 1 499 712 et 32 768 octets avant fermeture du dernier handle. Le surcoût médian local est d’environ 20 ms et 2,60 Mio de working set. Le pic du processus complet sur le poste de référence relève de C01E.


## C01D — Intégration desktop

- Tauri ouvre le référentiel dans le worker natif lors de `initialize_cases`. Le service contrôle DPAPI par un aller-retour sur une valeur de test avant d’ouvrir et de migrer la base. Tauri lance ensuite la récupération et renvoie la liste et les incidents. Une indisponibilité, un schéma incompatible ou un échec global de reprise bloque les opérations. Une contention entre instances peut être suivie d’une nouvelle tentative. Un journal individuel illisible ou ambigu reste visible avec son identifiant d’opération.
- La liste charge les noms et dates d’utilisation. L’ouverture charge uniquement la révision active du dossier demandé et son historique. Le dictionnaire est libéré après calcul du nombre de correspondances. La restauration relit la révision demandée à la volée. Pour une révision historique, Tauri contrôle aussi le dossier, le statut publié et la révision de l’opération sélectionnée. Pour le dictionnaire actif, Tauri vérifie la tête affichée auprès du service et l’interface demande une actualisation si elle est devenue obsolète.
- Le brouillon natif associe le dossier, la génération de sélection, la révision attendue, l’identité et le SHA-256 de la source, et l’identifiant d’opération que le protocole journalisera. La revue conserve le glisser-déposer, les ajouts et exclusions manuels et l’annulation. Le service vérifie et réécrit le plan avec le dictionnaire attendu pour produire l’aperçu. Toute modification du plan invalide l’empreinte de l’aperçu. L’export vérifie à nouveau la source et les octets approuvés, puis la transaction revalide la tête. Une revue périmée impose une nouvelle analyse. Le résultat « exporté » exige la réponse `published`.
- React distingue le dossier ouvert, l’analyse, la revue, le plan validé, la publication et les états de l’historique. Une génération de sélection protège les opérations natives et les réponses tardives. Le changement de dossier enlève la revue, la réponse collée et le dictionnaire historique sélectionné. La fenêtre empêche une fermeture ordinaire pendant le travail exclusif. Un arrêt forcé laisse le journal C01C décider du résultat au prochain démarrage.
- Les métadonnées et correspondances restent sous DPAPI et aucun dictionnaire persistant ne transite par IPC. Les événements de dépôt ne contiennent que la sélection, la phase et le jeton ou le code d’erreur. Les chemins d’export, aperçus et réponses entrent dans le WebView uniquement pour les actions ou vues correspondantes. Ils restent en mémoire, avec WebView2 configuré en navigation privée et des champs sans saisie assistée. La qualification des fichiers auxiliaires WebView2 et des ACL reste requise. L’application interroge le moteur sans le charger au démarrage. GLiNER est chargé à la première analyse et le téléchargement épinglé reste limité à une installation ou réparation du cache.
- Les actions Explorer, presse-papiers fichier et vérification passent par le contrôle natif de l’export sous handle. Un fichier externe disparu, modifié ou inaccessible conserve son entrée. La suppression confirmée retire le dossier et ses dictionnaires et garde les TXT publiés. Le service refuse la suppression si le journal contient une opération active, ambiguë ou illisible. Le même processus refuse la suppression du dossier pendant une revue ou un export.
- Une collision avant le journal permet de changer de nom ou de dossier et de reprendre la revue validée. Une erreur pendant ou après le commit exige de consulter l’historique ou de vérifier les exports interrompus. Le service garde l’état `attention` quand les preuves ne permettent pas une décision sûre. La résolution manuelle de cet état et le remplacement durable d’un fichier existant restent indisponibles.
- La destination doit être accessible en local et sur NTFS. Le service refuse le réseau, les points de réanalyse, chemins redirigés et alias de l’original. Son contrôle porte sur les propriétés du chemin et du volume. Il ne couvre pas tous les clients de synchronisation et peut accepter un lecteur amovible NTFS sans redirection. Ces destinations restent hors qualification. Utiliser un dossier NTFS local fixe et non synchronisé lors de la qualification.

### Contrat IPC

| Commandes | Données et responsabilité |
| --- | --- |
| `initialize_cases`, `create_case`, `open_case`, `rename_case`, `delete_case`, `case_history` | Dossiers protégés, récupération, génération de sélection et métadonnées documentaires. Passer un identifiant nul à `open_case` ferme la sélection. |
| `get_model_status`, `retry_model`, `pick_txt_review`, `get_txt_review`, `approve_txt_review`, `cancel_txt_review` | Modèle différé, progression, brouillon lié à la sélection et à la révision, validation du plan. |
| `export_txt`, `verify_case_export`, `reveal_in_folder`, `copy_file_to_clipboard` | Choix natif d’un dossier, publication C01C, vérification de l’artefact exact avant utilisation. |
| `deanonymize_text`, `copy_text_to_clipboard` | Restauration liée à la sélection et à la révision exacte. L’identifiant d’export est requis pour la sélection historique. |

### Qualification C01E du ZIP et de Setup

Utiliser la sortie du [workflow Windows TXT](../../.github/workflows/windows-experimental.yml) pour le commit candidat. Consigner le commit, le SHA-256 des deux distributions, les versions Windows 11, WebView2 et ORT, le type de volume et les privilèges du compte. Installer ou extraire dans une VM propre, sous un compte standard, sans Python, Node ni Rust. N’utiliser que des données synthétiques. Répéter la procédure pour les deux distributions.

1. Démarrer avec un cache GLiNER vide. Mesurer l’apparition de la fenêtre et la disponibilité des dossiers. Créer le dossier A avant tout import. Confirmer l’absence de téléchargement à ce stade. Importer `premier.txt` avec `Contact : c01d.fixture.a@bureau.invalid.`, valider les détections et le texte de l’aperçu. Exporter `premier.anon.txt` vers un dossier NTFS local. Noter le pseudonyme émis, les empreintes des fichiers et la révision dans l’historique.
2. Fermer complètement PseudoCraft. Couper le réseau, relancer et rouvrir A. Coller un texte contenant le premier pseudonyme et vérifier la restauration par le dictionnaire actif. Importer `second.txt` qui reprend la première adresse et ajoute `c01d.fixture.b@autre.invalid`. Vérifier la réutilisation de la première correspondance dans l’aperçu et le nouveau pseudonyme. Exporter et vérifier les deux lignes d’historique et l’intégrité des originaux.
3. Créer B et vérifier que le pseudonyme de A ne s’y restaure pas. Fermer B, rouvrir A, puis restaurer avec la révision du premier document. Répéter après redémarrage. Vérifier le renommage, la confirmation et l’annulation d’une suppression, puis supprimer B et vérifier la conservation de ses fichiers publiés s’il en possède.
4. Annuler la sélection de source, la revue et la destination. Rejouer le dépôt natif et la sélection manuelle d’un passage Unicode. Essayer une cible existante, la source, un lien, un chemin réseau, les dossiers synchronisés et différents supports. Vérifier le refus des cibles hors profil qualifié ou consigner le résultat réel pour les destinations non garanties. Renommer ou modifier un export avec un outil externe, lancer « Vérifier le fichier », puis vérifier l’historique et l’accès à la restauration historique.
5. Ouvrir deux instances. Approuver une revue dans la première, exporter un document qui fait avancer le dictionnaire dans la seconde, puis vérifier le refus de la première à l’export. Tester deux exports concurrents, le double clic, le changement de dossier pendant l’analyse et la revue, et la suppression pendant une publication. Fermer la fenêtre pendant l’export et vérifier la protection de la publication.
6. Rejouer les interruptions aux frontières couvertes par les tests du service sur une base isolée. Avec une fixture native d’export interrompu, relancer le desktop et vérifier les statuts publié, abandonné et intervention nécessaire. Pour une cible apparue entre-temps ou un temporaire altéré, vérifier la conservation de tous les fichiers, la présence du diagnostic avec identifiant et le refus de supprimer le dossier. Vérifier l’idempotence. Rejouer les tests d’accès depuis un deuxième compte Windows, d’intégrité SQLite et de panne DPAPI sans réinitialisation de la base.
7. Vérifier la restauration après mise à niveau, les ACL de la base, de ses auxiliaires et des TXT de travail, ainsi que l’absence de marqueurs en clair dans SQLite, les diagnostics et le profil WebView2. Observer le réseau du processus et de ses enfants pour exclure les communications nouvelles, avec et sans cache. Consigner les durées fenêtre, liste, ouverture, inférence à froid et à chaud, export et restauration. Mesurer le pic de mémoire de l’arbre de processus avec WebView2. Rejouer la [matrice M4](M4-tasks.md) sur le parcours C01D.

### Résultats C01D sur le poste de développement

| Vérification | Résultat |
| --- | --- |
| Frontend | 30 tests réussis, compatibilité Tauri vérifiée et build TypeScript/Vite réussi. Couverture de la création, du changement de dossier, de la revue manuelle, de l’historique, de la restauration et de la suppression, des erreurs de stockage, des destinations occupées et des réponses périmées. |
| Rust sur WSL | 35 tests core et service réussis en configuration par défaut, 37 avec le moteur natif. Les deux tests GLiNER de cette seconde suite ont été joués sous Windows. Les deux bancs de mesure C01 restent exclus du décompte. Formatage, Clippy et `git diff --check` réussis. |
| Rust natif sous Windows 11 | 47 tests réussis, dont 23 core, 16 service et 8 desktop, après compilation croisée x64 GNU verrouillée. Les quatre tests du modèle et du cache initialement ignorés ont été exécutés avec les actifs locaux épinglés. DPAPI, SQLite, NTFS, arrêt de processus, collisions, révisions et isolation exercés. Clippy Windows x64 GNU réussi avec avertissements bloquants. |
| Interface Windows | Ouverture de WebView2, chargement de la liste et création d’un dossier confirmés. Le sélecteur natif s’ouvre. L’automate n’a pas pu piloter son champ de nom de fichier de façon fiable. Le parcours complet par l’interface reste à rejouer en C01E. |
| MSVC et distribution | Le passage croisé local manque de chaîne C/ressources MSVC pour Oniguruma, ring et les ressources Tauri. Le workflow Windows natif conserve les filtres du service, les tests Rust et frontend, le build verrouillé et le conditionnement ZIP et NSIS. Le ZIP embarque désormais cette procédure. L’exécution CI et la qualification des deux packages restent ouvertes. |

Sur le binaire de développement x64 GNU et Windows 11 build 26300, l’automatisation WebView2 a observé la fenêtre entre 0,37 et 1,60 s après le lancement et la commande de création accessible entre 0,69 et 1,83 s. Le working set de l’arbre de processus était de 351 à 369 Mio avant chargement de GLiNER, sur quatre ouvertures observées. Ces relevés ponctuels incluent les délais de sondage de l’automate et ne constituent pas une mesure de release.
