# Worker PDFium Rust isolé (recherche seulement)

Ce binaire est **hors workspace desktop**. Il n’importe, n’anonymise et
n’exporte aucun PDF. L'ouverture par PDFium signifie « ouvert par un second
lecteur », pas « valide selon le profil PseudoCraft » ni « couverture
d’extraction connue ». Il ne tente pas de vérifier les xref, l’exhaustivité
des pixels ou la fidélité textuelle indépendamment de PDFium.

## Runtime épinglé

Le seul binaire admis est le `libpdfium.so` Linux glibc x86-64 extrait du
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
refuse les autres hashes et plateformes. Le port Windows nécessiterait un
runtime signé et épinglé séparément, la revue du chargement des DLL, ainsi
qu’un confinement Windows et des essais dédiés. Rien de cela n’est qualifié ici.

## Protocole borné

Cette CLI prend les octets du PDF sur **stdin**. Elle ne reçoit aucun chemin
de document, ne fait pas d’accès réseau, et n’a pas de mode d’écriture de
fichier. Le chemin de bibliothèque est absolu et fourni par le superviseur,
jamais par un PDF ou ses métadonnées.

```sh
cargo build --locked --release
worker=target/release/pseudocraft-pdfium-worker
"$worker" --self-test
"$worker" --library /absolute/trusted/libpdfium.so inspect < synthetic.pdf
"$worker" --library /absolute/trusted/libpdfium.so render 0 200 < synthetic.pdf > synthetic.pgm
python3 smoke.py --worker "$worker" --library /absolute/trusted/libpdfium.so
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
