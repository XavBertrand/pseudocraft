# Worker PDFium Rust isolé (recherche seulement)

Ce binaire est **hors workspace desktop**. Il n’importe, n’anonymise et
n’exporte aucun PDF. L'ouverture par PDFium signifie « ouvert par un second
lecteur », pas « valide selon le profil PseudoCraft » ni « couverture
d’extraction connue ». Il ne tente pas de vérifier les xref, l’exhaustivité
des pixels ou la fidélité textuelle indépendamment de PDFium.

## Runtime épinglé

Le seul binaire admis sous Linux est le `libpdfium.so` Linux glibc x86-64 extrait du
[pypdfium2 5.15.2 publié sur PyPI](https://pypi.org/project/pypdfium2/5.15.2/#files).
La roue est
`pypdfium2-5.15.2-py3-none-manylinux_2_17_x86_64.manylinux2014_x86_64.whl`,
SHA-256 `dc31aea5b0fb9fefc9b537a65f4113980b2c40798445736a7e6565bc85161e37`.
Dans la roue, le composant `pypdfium2_raw/libpdfium.so` a le SHA-256
`c76dc0f7839644bfa7c3e3107a6068df714e339c861bb7d4519907b821d427f9`.
Le manifeste de ce composant indique PDFium **159.0.8149.0**,
`origin=sourcebuild-toolchained`, `flags=[]`, sans identifiant de commit
(`hash=null`). L’identité vérifiée repose donc sur les empreintes des octets
de distribution, pas sur une reproduction bit à bit du build source. L’ABI
utilisée est le sous-ensemble public de
[fpdfview.h](https://pdfium.googlesource.com/pdfium/+/refs/heads/chromium/8149/public/fpdfview.h)
et
[fpdf_progressive.h](https://pdfium.googlesource.com/pdfium/+/refs/heads/chromium/8149/public/fpdf_progressive.h).
Voir la [licence et les notices de la distribution](https://github.com/pypdfium2-team/pypdfium2/tree/5.15.2) et
la [licence PDFium](https://pdfium.googlesource.com/pdfium/+/refs/heads/chromium/8149/LICENSE)
avant une éventuelle redistribution. Aucun poids ni binaire amont n’est
inclus dans cette branche.

Python n’est pas utilisé par le worker Rust ; il peut seulement servir au
téléchargement d’une roue ou au script de tests synthétiques. Le worker
refuse les autres hashes et plateformes. L’adaptateur MSVC ci-dessous reste limité aux fixtures analytiques ; un
confinement Windows et une qualification séparée sont requis pour aller plus loin.

## Protocole borné

Cette CLI prend les octets du PDF sur **stdin**. Elle ne reçoit aucun chemin
de document, ne fait pas d’accès réseau, et n’a pas de mode d’écriture de
fichier. Le chemin de bibliothèque est absolu et fourni par le superviseur,
jamais par un PDF ou ses métadonnées.

```sh
cargo build --locked --release --manifest-path crates/pdfium-worker/Cargo.toml
worker=crates/pdfium-worker/target/release/pseudocraft-pdfium-worker
"$worker" --self-test
"$worker" --library /absolute/trusted/libpdfium.so inspect < synthetic.pdf
"$worker" --library /absolute/trusted/libpdfium.so render 0 200 < synthetic.pdf > synthetic.pgm
python3 research/pdf-compat/pdfium-worker/smoke.py --worker "$worker" --library /absolute/trusted/libpdfium.so
```

- `inspect`: un JSON UTF-8 d’une ligne, `schema=1`, `status=opened`,
  `page_count`, et jusqu’à 32 objets `pages`. L’index est à partir de zéro ;
  `geometry_read` fournit les tailles affichées en points, rotation PDF
  déclarée comprise, et indique si la géométrie est dans le budget 200 ppp.
  `page_load` ou `page_geometry_limit` reste visible à l’index concerné.
  L’inspection ne prétend pas avoir rendu la page.
- `render INDEX DPI`: une seule image PGM binaire (P5), avec fond blanc,
  après retour PDFium `DONE` du moteur progressif. Pas d’annotations et
  aucun rendu supplémentaire ; l’orientation PDFium native est préservée,
  sans rotation externe ni LCNet. DPI entier de 36 à 200, maximum 3 000 px
  de côté et 6 millions de pixels (6 millions d’octets utiles), 4 096 points
  de côté maximum. Le superviseur doit valider l’en-tête, les dimensions,
  la longueur exacte **et** le statut de sortie, sinon jeter le cadre entier.
- Entrée maximale 16 Mio, au plus 32 pages par document. Les PDF chiffrés,
  y compris les cas où un mot de passe vide laisse ouvrir la structure,
  sont refusés quand PDFium signale un gestionnaire de sécurité.
- Toute erreur sort avec code 2 et un petit JSON d’état fixe sur stderr.
  Aucun texte, chemin du PDF, nom original, détail brut de parseur ou
  token de document n’est renvoyé. Un crash/timeout est un échec, pas une
  réponse partielle qualifiée.

## Frontière de sécurité

**Ne pas lancer ce worker seul sur une source privée ou non fiable.** Le
superviseur doit exécuter un worker neuf par document et isoler le système
de fichiers hôte, le réseau et l’IPC ; fixer un plafond de durée, mémoire,
CPU, descripteurs, processus et octets de sortie ; tuer toute l’unité en
cas d’échec ; et ne pas persister les images privées. Il doit assainir les
variables du chargeur dynamique et monter le binaire et la bibliothèque
vérifiés en lecture seule, sans chemin substituable par un tiers, afin de
protéger aussi l’intervalle entre vérification de l’empreinte et `dlopen`.
Il ne faut pas fournir de handles de données ou de réseau hors protocole.

Le worker lui-même ajoute une barrière Linux seccomp **fail-closed** avant
de lire le document, synchronisée à tous les threads. Elle refuse
`execve` et `execveat` et rejette les ABI non prévues. Elle n’est **pas**
un confinement de fichiers, de réseau, d’IPC ou de ressources ; seule la
protection du superviseur en décide. `--self-test` installe cette barrière
sans bibliothèque PDFium ni document et vérifie les deux refus sur des
chemins vides, sans lancer un autre programme.

Seules les APIs publiques nécessaires sont chargées. Aucun environnement
de formulaire, appel JavaScript ou XFA, déclenchement d’action, suivi de
lien, accès à un fichier joint ou rendu d’annotation ne sont exposés.
Le callback progressif est une fonction interne constante ; PDFium ne
reçoit aucun secret ni capacité hôte. Ces choix n’impliquent pas que le
parseur C++ ne présente aucun risque. Les limites des pixels/de l’entrée
ne bornent pas le coût interne de toute construction PDF ; le timeout
et les limites OS restent indispensables.

## Validation effectuée

Linux glibc x86-64, Rust 1.95, build release avec verrou Cargo hors réseau :
test unitaire des tailles et smoke analytique réussis. Le smoke vérifie les
deux refus d’exécution, les dimensions renvoyées, une image PGM réellement
noire et blanche, la taille et la rotation déclarée, et les refus sur
entrée invalide, limite d’octets, limite de pages, géométrie et bibliothèque
non épinglée. Les preuves du confinement extérieur et les comparaisons de
couverture éventuelles relèvent du rapport de recherche parent.

## Windows 11 x64 : vérification synthétique uniquement

L’adaptateur `x86_64-pc-windows-msvc` ne rend que les **octets exacts**
du petit corpus analytique de `smoke.py`. Le gate SHA-256 est appliqué
avant l’ouverture de la DLL ou le premier appel PDFium. Un autre bloc
d’octets, même un PDF valide, est refusé avec `windows_synthetic_only`.
Ne jamais présenter ce gate comme une isolation OS, ni lui transmettre
des pièces confidentielles. `--self-test` reste Linux uniquement.
Pour l’isolation Windows, voir [le plan séparé](../WINDOWS-ISOLATION.md).

### Provenance et intégrité Windows

Télécharger séparément la roue publique épinglée
[pypdfium2 5.15.2 win_amd64](https://pypi.org/project/pypdfium2/5.15.2/#pypdfium2-5.15.2-py3-none-win_amd64.whl)
([fichier exact](https://files.pythonhosted.org/packages/fe/7f/8aa446529fa14523e5c18f89e823afc95526689f76a75efe68a82a10d850/pypdfium2-5.15.2-py3-none-win_amd64.whl)).
PyPI indique une attestation **de publication de la roue**, au commit du
projet de distribution [`03134b8`](https://github.com/pypdfium2-team/pypdfium2/tree/03134b8716ca8791cefedb3ed7e3db12bbe865dd).
L’attestation n’établit ni une compilation reproductible côté PDFium,
ni une signature Authenticode de la DLL.

| Élément | Attendu |
|---|---|
| SHA-256 roue | `74d1bace34fb01c660d0b64344d5a4b7d276942b7c6623c88ab59ea21c5acfbd` |
| DLL `pypdfium2_raw/pdfium.dll` | 7 835 648 octets, PE32+ x86-64 |
| SHA-256 DLL | `42d87f68957d745ce9377dfb1d8d63691e19082a7ec29ff421d22779d3142b29` |
| `pypdfium2_raw/version.json` | 159.0.8149.0, `origin=sourcebuild-toolchained`, `flags=[]`, `hash=null` |
| Imports PE directs | `KERNEL32.dll`, `ADVAPI32.dll`, `GDI32.dll`, `USER32.dll`; pas de table d’import retardé |
| Authenticode | Annuaire PE de certificats vide; pas de promesse de signature Windows |
| Licences | Notice [PDFium de l’amont](https://pdfium.googlesource.com/pdfium/+/refs/heads/chromium/8149/LICENSE) de type BSD à trois clauses; la roue inclut les notices du build dans `*.dist-info/licenses/BUILD_LICENSES/`. Ne pas déduire une licence unique des composants associés. Rien n’est redistribué ici. |

La roue et la DLL ont été vérifiées octet par octet; les imports et les
exports d’ABI utilisés ont été inspectés statiquement dans la table PE.
La DLL est ouverte en lecture seule avec partage en lecture uniquement et sans
suivre le point de réanalyse final, vérifiée, puis chargée via chemin absolu
local et [recherche de dépendances limitée à System32](https://learn.microsoft.com/en-us/windows/win32/api/libloaderapi/nf-libloaderapi-loadlibraryexw).
Le handle de vérification reste ouvert pendant le chargement. Cela ne
protège pas contre un remplacement du répertoire parent par un tiers :
le dossier de test doit être privé, non partagé, sur un volume Windows local,
et non modifiable par un processus non fiable. Le produit et le packaging
ne sont pas modifiés.

### Rejouer le smoke

Depuis un répertoire privé local de test, compiler avec Rust 1.95 et MSVC x64,
puis déconnecter le réseau avant l’exécution. Le script de staging local ne
fait aucun accès réseau et n’installe pas le paquet Python. Créer une
destination nouvelle et inaccessible aux autres comptes sur cette VM. Exemple :

```powershell
cargo test --locked --manifest-path crates/pdfium-worker/Cargo.toml --target x86_64-pc-windows-msvc
cargo build --locked --release --manifest-path crates/pdfium-worker/Cargo.toml --target x86_64-pc-windows-msvc
py -3 research/pdf-compat/pdfium-worker/windows_asset.py .\pypdfium2-5.15.2-py3-none-win_amd64.whl .\runtime-smoke
py -3 research/pdf-compat/pdfium-worker/smoke.py --worker .\crates\pdfium-worker\target\x86_64-pc-windows-msvc\release\pseudocraft-pdfium-worker.exe --library .\runtime-smoke\pdfium.dll
```

Le test vérifie P5 et dimensions, preuve noir/blanc, rotation déclarée,
refus de limite, DLL falsifiée, refus des entrées hors corpus et absence de
prétention de scellement. Le runner ne prend aucun chemin de PDF : il
génère des figures analytiques en mémoire, sans texte ou donnée privée.
**Compilation croisée MSVC et exécution Windows sont des contrôles
distincts; un smoke positif n’est pas une preuve AppContainer, Job Object,
ACL, DPAPI, réseau bloqué, packaging ou aptitude à des pièces réelles.**
