# Qualification synthétique du bac à sable Windows (recherche)

L’attestation actuelle est décrite dans [NETWORK-BOUNDARY.md](NETWORK-BOUNDARY.md).
Les essais de connexion documentés plus bas sont historiques et ne font plus
partie du verdict par défaut.

## Hôte réutilisable et qualification

La bibliothèque par défaut expose le lanceur isolé utilisé par PseudoCraft,
sans activer le binaire de qualification. Le mode de lancement production
est le seul compilé par défaut. Les sondes synthétiques DPAPI, Winsock,
WinHTTP et la collecte historique d’événements WFP ne sont compilées
que pour la qualification explicite (`--features probe`). Le contrôle
production en lecture seule de BFE, des exemptions et des règles WFP liées
au SID reste en place dans la bibliothèque.

Le chemin production est découpé par responsabilité : profil et
environnement minimal (`launch/profile.rs`), preuve du jeton suspendu
(`launch/token.rs`), identité des handles et transfert borné
(`launch/ipc.rs`), création du processus et Job (`launch.rs`).
Les variantes de lancement synthétiques sont séparées dans
`launch/probe.rs`, avec les cas de qualification dans `probe/`.
Les variantes historiques ne sont pas un mode de secours.

Le binaire synthétique ne reçoit **aucun PDF utilisateur**. Son mode
superviseur `qualify` copie au besoin deux binaires **de confiance** dans
une zone temporaire dont il donne lecture/exécution au SID isolé. Le
profil AppContainer et cette zone appartiennent à cet essai. Ils ne sont
pas réutilisés pour des traitements ultérieurs.

## Protocole et vérifications

Sur Windows x64, en compte bureautique (pas d'élévation), exécuter :

```powershell
cargo build --locked --release --features probe --manifest-path crates/windows-sandbox/Cargo.toml
$probe = 'crates/windows-sandbox/target/release/pseudocraft-windows-sandbox-probe.exe'
& $probe qualify
if ($LASTEXITCODE -ne 0) { throw 'Qualification synthétique refusée' }

# Variante en présence du worker et de la DLL épinglée, issus du banc PDFium.
& $probe qualify --worker $workerAbsolutePath --library $verifiedPdfiumDllAbsolutePath
if ($LASTEXITCODE -ne 0) { throw 'Qualification synthétique PDFium refusée' }
```

Le superviseur utilise des tuyaux anonymes (stdin, stdout et stderr) et
la liste explicite de handles héritable. Aucun fichier PDF n'est mis à
disposition de l'enfant ; le seul document possible est un PDF vectoriel
minuscule généré par le code avec un rectangle noir. Le mode complet
passe cette fixture exacte à la CLI Rust PDFium et vérifie l'en-tête
et la longueur du raster P5 ainsi que deux pixels attendus. La DLL
est vérifiée par le worker avant chargement ; ce superviseur ne doit
recevoir que des binaires de compilation que l'opérateur a sélectionnés.

Avant de reprendre le thread suspendu, le superviseur confirme que le
jeton est AppContainer, porte **exactement le SID du profil créé**, ne
contient aucune capacité et appartient au Job. Il exige l'opt-out LPAC
à la création et en vérifie l'effet sur le jeton réel via
[AccessCheck](https://learn.microsoft.com/en-us/windows/win32/api/securitybaseapi/nf-securitybaseapi-accesscheck)
sur deux descripteurs de sécurité construits en mémoire : le contrôle
avec le SID du conteneur doit autoriser la lecture, celui avec
`ALL_APPLICATION_PACKAGES` (`S-1-15-2-1`) doit la refuser. Les deux
accordent la même lecture à `Everyone` du côté utilisateur/groupes.
Un résultat ambigu, un refus du contrôle ou une erreur API ne compte
jamais comme preuve. Aucun descripteur du système n’est modifié et le
superviseur n’usurpe pas le jeton du worker. Cette preuve d’accès ciblée
n’est pas une API universelle « IsLPAC ». Elle remplace la requête
Win32 sans contrat publié `TokenIsLessPrivilegedAppContainer`, qui
retournait 87 sur le runner Windows.

Aucune rétrogradation vers un jeton de bureau ou un AppContainer moins
strict n'est proposée. Le Job a une seule place de processus et
aucune autorisation de s'en détacher, ferme les processus restants quand
le handle est fermé, limite la validation à 512 Mio de mémoire
engagée et 4 s CPU utilisateur. Le temps mural est aussi limité. Les
pipes sont bornés : 16 Kio en sortie standard pour les sondes,
6 000 064 octets pour le rendu de production, et 4 Kio en erreur
(une erreur écrite par l’enfant entraîne un refus). Le PDF de production
est transmis en mémoire via stdin (au plus 16 Mio). Une sortie excessive
et le délai se vérifient
sur des cas distincts, avec récupération du processus par le Job.

Le programme synthétique vérifie effectivement, lorsqu'il s'exécute :

- lecture accordée au fichier factice du répertoire réservé et refus
  de lire et modifier le fichier sentinelle (en dehors de ce répertoire) ;
- refus de créer un fichier dans la zone lecture/exécution ;
- BFE actif selon le gestionnaire de services, sans changer l’état du service ;
- absence d’exemption pour le SID et inventaire WFP visible en lecture seule ;
- absence d'accès au canal nommé local du superviseur ;
- refus d'un processus enfant et de dépasser la mémoire engagée ;
- échec géré pour un dépassement de délai, un dépassement de sortie
  et un arrêt brutal sur des processus séparés.

La qualification est atomique : une incapacité à établir l'une de
ces preuves est un échec. Pas d'exemption boucle locale ni de capacité
réseau à ajouter pour « faire passer » le test. Un succès sur un runner
Windows Server ne qualifie pas Windows 11 x64 ni le poste cible à 8 Go.

### Environnement explicite de l’enfant

Le premier lancement de qualification sur le runner Windows a retourné
`ERROR_ENVVAR_NOT_FOUND (203)` avec un bloc limité à `SystemRoot`.
Le lanceur transmet désormais exactement quatre variables : `SystemRoot`
obtenu via Windows, `LOCALAPPDATA` issu de
[GetAppContainerFolderPath](https://learn.microsoft.com/en-us/windows/win32/api/userenv/nf-userenv-getappcontainerfolderpath)
sur le SID du profil éphémère, et `TEMP`/`TMP` dans son sous-dossier
`Temp`, comme décrit dans la
[documentation AppContainer](https://learn.microsoft.com/en-us/windows/win32/secauthz/implementing-an-appcontainer).
Il exige un chemin de volume local `Packages/<nouveau profil>/AC` et
n’hérite ni du `PATH`, ni du `USERPROFILE`, ni des autres variables du
parent. Une résolution invalide interdit le lancement, sans repli. Cette
correction ne change ni les ACL, ni les capacités, ni le Job ; son effet
sur l’erreur 203 est à vérifier par exécution Windows.

## Périmètre et limites

L'assurance porte sur les ressources et sondes **précises** ci-dessus.
LPAC dépend du système et des ACL réellement en place. DLL et polices
peuvent encore avoir des accès d'exécution ou lecture du système ; un
AppContainer dispose notamment d'un espace privé à lui. Ce programme
ne prétend pas interdire toute écriture dans cet espace privé ni mesurer
toutes les connexions réseau possibles. Il n'utilise pas Win32k lockdown,
ni une politique de signatures globale, ni une interception WFP.
Le worker PDFium et le superviseur doivent rester désactivés pour
les documents réels tant que la qualification Windows complète n'est
pas obtenue. Si le test est lancé dans un Job existant qui interdit un Job
imbriqué, l'affectation échoue **avant** toute exécution de l'enfant.

Les API et arguments reposent sur les documentations Microsoft de
[lancement AppContainer / LPAC](https://learn.microsoft.com/en-us/windows/win32/secauthz/implementing-an-appcontainer),
[attributs de création](https://learn.microsoft.com/en-us/windows/win32/api/processthreadsapi/nf-processthreadsapi-updateprocthreadattribute),
[descripteurs héritables](https://learn.microsoft.com/en-us/windows/win32/procthread/inheritance)
et [Job Objects](https://learn.microsoft.com/en-us/windows/win32/procthread/job-objects).

### Vérifications réellement effectuées

Type-check et Clippy strict ciblant `x86_64-pc-windows-msvc` depuis Linux
avec Rust 1.95 (dépendances épinglées). Ce contrôle ne lance aucun appel
Win32. L'exécution du test sur un Windows réel et le passage de la
fixture PDFium sous le jeton LPAC restent à démontrer. Aucun PDF ni
binaire de distribution n'est inclus dans ce dossier.

### Interpreting startup diagnostics

`lpac_startup` runs the staged, trusted qualification executable under the
same verified token, job and three allowed handles, with empty input. Its
fixed reply proves that the child reached application code without loading
PDFium or exercising the test network and host resources. `lpac_restrictions`
then probes isolation; `pdfium_render` runs the separately pinned worker on
the analytical fixture. These labels add no runtime permissions and do not
dump child output, environment, paths, or DLL search locations.

A failure `worker_exit:0xc0000142:status_dll_init_failed` means Windows
reported failure during DLL initialization. It does not identify a DLL. If
prefixed with `lpac_startup`, PDFium did not run; diagnose the OS/runtime
environment on a clean Windows 11 standard-user session. No files outside the
existing sandbox staging grant, window-station/desktop privileges, network
exceptions, DLL allowlist changes, or unsandboxed fallback are granted by the
diagnostic.

### Isoler un échec du chargeur (0xC0000142)

Le [run 47301298000](https://github.com/XavBertrand/pseudocraft/actions/runs/47301298000)
échoue au démarrage du binaire de sonde réutilisé comme enfant, **avant tout
chargement de PDFium par cet enfant**. Le smoke non isolé rend la fixture.
[0xC0000142](https://learn.microsoft.com/en-us/openspecs/windows_protocols/ms-erref/596a1078-e883-4972-9bbc-49e60bebca55)
ne nomme pas la DLL responsable. Dans ce kit, les imports directs PE mesurés
sont :

| Image | Dépendances distinctives, en plus des API cœurs |
|---|---|
| Sonde Rust (image du courtier) | ADVAPI32, USERENV, COMBASE, WS2_32, VCRUNTIME140 et API UCRT |
| Worker Rust | VCRUNTIME140 et API UCRT ; aucune importation statique de PDFium |
| DLL PDFium | ADVAPI32, GDI32 et USER32 ; pas de table d'import retardé |

Le nouveau kit utilise un exercice différentiel, sans PDF, sous **exactement
la même politique LPAC**, avec le SID attendu, les ACL témoins et le même
Job Object. Les trois enfants écrivent seulement un marqueur fixe :

- `kernel32_only` : programme sans bibliothèque standard Rust ni CRT.
- `pdfium_worker_image` : image habituelle du worker, sans chargement de PDFium.
- `rust_broker_image` : image Rust de la sonde, sans appeler les API sensibles.

Si seul le premier passe, il faut rechercher une dépendance partagée Rust/CRT ;
si les deux premiers passent, les dépendances propres au courtier sont la
piste suivante. Si les trois échouent au même endroit, le chargeur ou le
contexte de lancement de l'hôte reste en cause, sans preuve sur une DLL précise.
La CI contrôle les imports du bootstrap et exécute la comparaison sur deux
images hébergées, [Windows 2022 et 2025](https://docs.github.com/en/actions/reference/runners/github-hosted-runners).
Aucune de ces images ne remplace un vrai poste Windows 11 standard. Le verdict
diagnostique ne remplace jamais l'ensemble des épreuves d'isolation.

**Alternatives :** un AppContainer empaqueté avec [Win32 app isolation/MSIX](https://learn.microsoft.com/en-us/windows/apps/get-started/intro-pack-dep-proc)
mérite qualification si la cause tient au lancement desktop non empaqueté.
Cela ne résout pas à lui seul la distribution ZIP sans installation ; ni Job
Object seul, ni ACL assouplies, ni exécution non confinée ne constituent un repli.

### Reproduction sur Windows 11 standard

Sur un poste Windows 11 standard, les trois sondes restent bloquées, avec
une boîte de dialogue d'erreur d'initialisation. Cela reproduit l'échec de
démarrage, pas un code NTSTATUS : le kit précédent appelait indistinctement
`timeout` un processus encore actif et une attente de fin de pipe expirée.
Sur les deux runners, Windows avait renvoyé directement `0xc0000142`.

Le courtier de **diagnostic autonome** active le [mode d'erreur hérité](https://learn.microsoft.com/en-us/windows/win32/api/errhandlingapi/nf-errhandlingapi-seterrormode)
pour éviter les boîtes de dialogue lorsque Windows respecte ce mode, sans
toucher au registre, à Tauri, au pare-feu, aux ACL, aux DLL ou aux capacités.
Cela ne garantit pas la suppression de toute fenêtre de chargement. Après
signalisation de l'enfant, son code est lu avant de drainer les pipes.
`execution_timeout` signifie « processus encore actif à l'échéance » ;
`pipe_drain_timeout` signifie « processus terminé avec succès, pipe sans fin
observée ». Un crash ne devient pas un délai de pipe.

Sur le bootstrap synthétique, trois comparaisons supplémentaires changent
une dimension observable à la fois :

- `lpac_no_handles` : pas de handles standard hérités ; l'enfant minimal émet
  seulement un code de sortie fixe, sans écrire, lire ou appeler PDFium ;
- `lpac_detached_console` : autre mode de console documenté, sans toucher
  aux ACL de la station de fenêtres ni au bureau du compte ;
- `standard_appcontainer` : opt-out LPAC absent, zéro capacité et même Job,
  avec preuve d'accès attendue différente sur l'ACL témoin ALL APPLICATION
  PACKAGES. Ce cas ne reçoit aucun document. Un succès ne constitue pas un
  mécanisme compensatoire ni une autorisation de livrer ce profil.

La qualification PDFium continue d'utiliser exclusivement le profil LPAC
strict et son protocole antérieur. Toute évolution livrable doit prouver
l'absence d'accès hôte, réseau et écritures et les limites de processus,
temps et mémoire, sous Windows 11 standard, indépendamment du choix du
bac à sable.

### Résultat de la matrice et changement de lancement

Le [run 47308686256](https://github.com/XavBertrand/pseudocraft/actions/runs/47308686256)
isole le déclencheur sur les deux Windows Server : le bootstrap échoue avec
`CREATE_NO_WINDOW`, y compris sans handles hérités et sous AppContainer
standard. Le même bootstrap démarre dans la même politique LPAC et le même
Job avec [`DETACHED_PROCESS`](https://learn.microsoft.com/en-us/windows/win32/procthread/process-creation-flags).
Cette variation ne change ni les ACL ni le jeton ni les capacités, et ne
donne pas accès à la console du parent. L'ancienne variante est conservée
uniquement dans la matrice zéro document. Toute la qualification de
confinement et le rendu de la fixture PDFium doivent encore passer dans
le mode détaché ; le démarrage du bootstrap seul ne suffit pas.

### Vérifications indépendantes en LPAC détaché

Le même problème a été reproduit sur un Windows 11 standard non modifié :
en mode détaché, la sonde de démarrage passe et Winsock échoue avec 10107
à l'initialisation. Le [run 47310981428](https://github.com/XavBertrand/pseudocraft/actions/runs/47310981428)
mesure indépendamment le rendu en sandbox : **3 nouveaux processus PDFium
par runner**, DLL vérifiée et fixture synthétique transmise par les pipes.
Le rendu, les ACL fichiers, le pipe extérieur, l'interdiction de créer des
enfants, les plafonds mémoire/sortie, le délai et la récupération après crash
passent sur Server 2022 et 2025. Les contrôles Winsock IPv4/IPv6 hors LPAC
se connectent aux serveurs témoins locaux ; sous LPAC, 10107 empêche
d'atteindre l'opération à qualifier. Le statut global reste négatif.

Les comparaisons suivantes sont séparées de la preuve dynamique :

- [Lire la configuration des exemptions](https://learn.microsoft.com/en-us/windows/win32/api/netfw/nf-netfw-networkisolationgetappcontainerconfig)
  pour le SID frais, sans changer de règle ni autoriser le réseau.
- Tester l'ouverture en lecture d'une clé du catalogue Winsock et comparer
  avec un AppContainer standard détaché sur de brèves sondes sans PDF.
  Un écart d'accès localise une différence, pas l'appel interne responsable
  de [10107](https://learn.microsoft.com/fr-fr/windows/desktop/winsock/windows-sockets-error-codes-2).
- Créer un blob fictif DPAPI dont le courtier vérifie le cycle exact,
  puis vérifier que l'enfant ne peut même pas lire son fichier. Cela ne
  prétend pas que DPAPI est globalement indisponible sous LPAC.
- Vérifier sur l'enfant suspendu qu'un pipe explicitement autorisé est le
  même objet noyau, et qu'un événement anonyme délibérément héritable mais
  exclu de la liste de handles n'est pas le même objet et n'a pas franchi
  la frontière. Les vérifications n'ouvrent aucun dossier ni secret réel.

Un échec de démarrage Winsock n'est ni un refus effectif de socket, ni une
connexion autorisée. Sans mesure dynamique suffisante et qualification de
la cible Windows 11, aucun PDF client n'est accepté dans cette voie.

### Vérification réseau indépendante de l'appel direct à WSAStartup

Sur un Windows 11 standard non modifié, le dernier kit a reproduit la
différence observée sur Server 2022 et 2025 : rendu PDFium répété seulement
sur la fixture, DPAPI fictif, handles, restrictions de processus et de
fichiers réussis ; ouverture du catalogue Winsock refusée en LPAC (5) mais
accordée en AppContainer standard. L'échec 10107 dans les deux familles
réseau est compatible avec cette différence de droits, mais
[10107 est générique](https://learn.microsoft.com/fr-fr/windows/desktop/winsock/windows-sockets-error-codes-2) :
l'observation seule ne désigne pas le sous-appel interne fautif.

Le nouveau banc invite à comparer des signaux différents. Il ne modifie
aucune politique Windows :

- [Diagnostic AppContainer de Windows](https://learn.microsoft.com/en-us/windows/win32/api/netfw/nf-netfw-networkisolationdiagnoseconnectfailureandgetinfo)
  dans l'enfant LPAC, avec deux littéraux de boucle locale. Il donne un avis
  de capacité, pas un événement de filtrage.
- [WinHTTP sans proxy](https://learn.microsoft.com/en-us/windows/win32/api/winhttp/nf-winhttp-winhttpopen)
  sur des récepteurs HTTP synthétiques éphémères, limités à 127.0.0.1 et ::1.
  Même méthode, requête fixe et réponse 204 hors conteneur puis dans le LPAC.
  Pas de résolution de noms, d'authentification, de redirection ni de trafic
  extérieur. Le code et la phase sont séparés ; un timeout ou une erreur
  générique n'est pas un refus de connexion démontré.
- Consultation facultative et en lecture seule des
  [événements WFP](https://learn.microsoft.com/en-us/windows/win32/api/fwpmu/nf-fwpmu-fwpmneteventenum2)
  déjà disponibles. Un drop n'est retenu que s'il correspond au SID exact
  du profil neuf, au binaire enfant, à la direction sortante TCP, à l'IP,
  au port et à la courte fenêtre de la tentative. S'il n'y a pas de trace
  ou si son accès est refusé, la preuve reste non concluante.

Ces diagnostics ne remplacent pas automatiquement les épreuves requises.
Une connexion HTTP inattendue fait échouer le kit ; l'absence de réception
ne suffit pas à le qualifier. Aucun PDF ni contenu utilisateur n'est utilisé.

### Attestation par défaut (schéma 2)

Voir [la décision de sécurité et les critères de publication](NETWORK-BOUNDARY.md).
`qualify` ne lance plus de sondes Winsock ni WinHTTP. Le résultat
`synthetic_boundary_attested` porte uniquement sur la mire dans le worker
isolé et le profil attesté sur le poste, pas sur l'application distribuée.
Les anciennes expérimentations sont conservées sous la commande explicite
`diagnose-legacy-network --worker <exe> --library <dll>`, hors du parcours
de qualification. Elles ne sont ni nécessaires ni suffisantes pour ce verdict.
