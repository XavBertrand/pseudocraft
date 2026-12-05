# Corpus de compatibilité PDF synthétique

Ce dossier ne contient **aucun PDF**. Le générateur produit 19 documents inventés dans un dossier de travail, plus un manifeste de vérités terrain. Taille totale des PDF obtenus : **48 965 octets**. Deux générations sur le même environnement ont été comparées octet pour octet, y compris le PDF chiffré legacy. N'utilisez pas ces scripts pour déposer des documents utilisateur dans le dépôt.

## Couverture

| Cas | Propriété vérifiée de la fixture |
|---|---|
| `plain` | PDF textuel classique et caractère français encodé en WinAnsi |
| `startxref-wrong` | Seul le pointeur `startxref` est erroné ; MuPDF signale une reconstruction de xref et retrouve le marqueur |
| `xref-stream`, `object-stream` | Xref sous forme de flux, puis objets de catalogue/page compressés dans un ObjStm |
| `incremental` | Deux révisions ; la dernière seule doit fournir le texte. Le marqueur remplacé est détecté comme anomalie s'il ressort |
| `flate`, `ascii85-flate`, `asciihex`, `runlength`, `lzw` | Flux textuels Flate, chaîne ASCII85+Flate, ASCIIHex, RunLength et LZW |
| `jpeg`, `jpx`, `ccitt` | Même principe de page mixte, texte natif et image séparée en DCT, JPEG2000 sans perte, ou fax G4. Le PDF ne contient pas de couche texte pour le badge image |
| `acroform`, `acroform-stale` | Valeur de champ cohérente avec l'apparence puis divergence explicite entre valeur `/V` et apparence `/AP`. Ne pas considérer la rubrique comme complète en extrayant une seule des deux |
| `password-rc4` | Vrai chiffrement RC4-128 à mot de passe fictif, cas d'interopérabilité historique seulement. MuPDF exige le mot de passe, rejette une valeur erronée et récupère le marqueur avec le bon |
| `inert-actions` | Un dictionnaire JavaScript `void 0` et un lien `example.invalid`, **jamais exécutés ni suivis** |
| `page-budget` | PDF ordinaire de 32 pages modestes. Un candidat est interrogé avec un plafond de 8 pages ; la référence lit seulement les 2 pages de preuve (première et dernière), sans mesurer un seuil produit |
| `unrecoverable` | Fichier tronqué sans arbre de pages exploitable, refusé par MuPDF |

**Contrôle indépendant 19/19** avec PyMuPDF 1.26.6 / MuPDF 1.26.11. Le contrôle vérifie les marqueurs attendus, l'absence de version supersédée, la différence forme/apparence, les deux dictionnaires d'action et le rendu des trois images. Les rectangles d'image sont contrôlés par contraste, fraction sombre (6,02–6,25 %) et empreinte de pixels ; ce n'est pas une validation OCR du badge. Les résultats structurés de cette qualification sont dans [reference.json](reference.json). Ce fichier n'est pas une mesure des candidats A/B/Q : `candidates_run=0`.

## Régénérer et qualifier

Depuis ce dossier, sous Linux :

```bash
python -m pip install -r requirements.txt
python generate.py /tmp/pdf-compat-synthetic
python qualify.py /tmp/pdf-compat-synthetic --output /tmp/pdf-compat-reference.json
```

Configurations vérifiées : Python 3.12.16, Pillow 13.0.0 (libjpeg-turbo 3.2.0, OpenJPEG 2.5.4, libtiff 4.7.2), pypdf 6.21.4, PyMuPDF 1.26.6. La police DejaVu Sans Bold est recherchée dans `/usr/share/fonts/truetype/dejavu` et peut être fournie avec `--fonts`. SHA-256 de `DejaVuSans-Bold.ttf` utilisé : `a4c5bc453ca281d90ea079e596da7ae0dfeb5777497c29ec254e76d97ff6f890`. La comparaison binaire entre plateformes exige les mêmes codecs et la même police, mais les assertions sémantiques n'exigent pas les mêmes pixels au bit près.

`qualify.py` accepte des adaptateurs optionnels A, B ou Q. Chaque adaptateur lit un PDF synthétique, annonce son état et peut produire les résultats de ses pages. Utilisez des adaptateurs qui ont déjà leurs propres contrôles de lecture, d'écriture et d'exécution :

```bash
python qualify.py /tmp/pdf-compat-synthetic --output /tmp/pdf-compat-matrix.json \
  --candidate 'A=/chemin/adaptateur-a {pdf} --max-pages {page_limit}' \
  --candidate 'B=/chemin/adaptateur-b {pdf} --max-pages {page_limit}' \
  --candidate 'Q=/chemin/adaptateur-q {pdf} --max-pages {page_limit} --password {password}'
```

Contrat de sortie : un objet JSON avec `outcome` (par exemple `ok`, `password_required`, `budget`, `quarantine`), `page_count` si connu, et `pages` contenant les pages effectivement explorées (champs textuels `text`, `native_text`, `lines`, etc.). On peut ajouter `form_values`, `repaired`, `has_active_content` et `review_required`. Le texte n'est pas persisté par le qualificateur, seuls les compteurs issus du manifeste le sont. Le nombre de pages effectivement explorées n'est vérifié que si l'adaptateur le renvoie. Les rotations/actions ne sont pas déclenchées par le qualificateur. Le processus interdit les sockets (seccomp, vérification à l'exécution), impose aux enfants un délai et des quotas d'espace mémoire/sortie, et ne lance pas de shell. Ce dispositif n'isole pas le système de fichiers de la machine ; ce n'est pas le sandbox PDF de production. Le test doit rester circonscrit aux fixtures synthétiques générées ici.
