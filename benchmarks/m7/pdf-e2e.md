# M7 · Qualification PDF → OCR → export TXT

Cette sonde est **réservée aux fixtures synthétiques**, sous Windows natif. Elle
ne s'applique pas aux documents réels. Elle ne modifie aucun comportement du
moteur et n'entre pas dans la distribution de PseudoCraft.

Elle emprunte le routeur PDF du produit, puis soit l'extraction native stricte,
soit OCR dans le parcours PDFium avec worker LPAC épinglé, sans second essai
hors confinement. Pour l'OCR, elle reconstruit uniquement le texte proposé
par la revue standard, sans correction opérateur ni omission de page. Elle
utilise les vrais modèles OCR et GLiNER déjà vérifiés localement. Un dossier
DPAPI et un export TXT durables sont créés dans un répertoire temporaire,
jamais dans les dossiers habituels de l'utilisateur. L'export est relu et
comparé à l'aperçu, puis restauré à l'identique avec sa révision. Les PDF et
exports temporaires ne doivent pas être archivés.

La sonde ne reproduit ni l'interface ni l'approbation humaine. Elle n'approuve
pas un choix d'identité obligatoire : le document est compté comme restant en
revue. Elle ne mesure pas l'export PDF ou Markdown, ni l'affectation des
cellules : le banc géométrique M7 garde ces mesures séparées.

## Contrat et lancement

Le manifeste, UTF-8, contient `version: 1`, `synthetic_only: true`, et
`cases`, une liste d'objets `{id,file,sha256,reference_text,sensitive_mentions}`.
Chaque PDF est un fichier frère, avec un nom ASCII simple finissant en
`.pdf`. Répéter une mention dans `sensitive_mentions` si elle apparaît
plusieurs fois dans la référence. Le hachage du PDF est vérifié avant de
transmettre une copie isolée au service. Les références doivent être annotées
indépendamment des prédictions et figées avant la campagne.

La CI Windows prépare les quatre PDF synthétiques épinglés déjà versionnés :
un PDF natif et trois cas OCR (imprimé, tourné et hybride). Pour préparer le
même manifeste localement, exécuter depuis la racine :

```powershell
$fixtureDirectory = Join-Path $env:TEMP ('pseudocraft-m7-fixtures-' + [Guid]::NewGuid().ToString('N'))
py -3 benchmarks/m7/prepare_pdf_e2e.py $fixtureDirectory
$MANIFEST = Join-Path $fixtureDirectory 'manifest.json'
```

Compiler avec la même empreinte du worker que l'application. La procédure
de préparation de PDFium est celle du workflow Windows expérimental ;
`WORKER_ASSETS` contient son worker et PDFium épinglés, `OCR_ASSETS`
les modèles OCR épinglés (y compris l'orientation pour le cas tourné), et
`ORT_DLL` la version CPU épinglée. Les chemins locaux sont fournis comme
arguments, jamais affichés par le rapport JSON.

```powershell
$env:PSEUDOCRAFT_PDFIUM_WORKER_SHA256 = (Get-FileHash -LiteralPath (Join-Path $WORKER_ASSETS 'pseudocraft-pdfium-worker.exe') -Algorithm SHA256).Hash.ToLowerInvariant()
cargo run --locked --release -p anonym-service --features ocr-preview,native-test-support --example m7_pdf_end_to_end -- $MANIFEST $WORKER_ASSETS $OCR_ASSETS $GLINER_DIR $ORT_DLL
```

## Lire le résultat

- **CER/WER** : distance d'édition sur caractères (Unicode NFC) et mots
  (séparation espaces), après uniformisation des blancs. Un dépassement
  du budget de comparaison donne `null`, pas zéro.
- **Omissions de lecture** : nombre de mentions de référence ne réapparaissant
  pas à l'identique dans la transcription (multiplicité plafonnée par le
  nombre d'annotations). Ceci détecte notamment une erreur OCR ; cela ne
  prouve pas qu'une version déformée ne contient plus de données sensibles.
- **Résidus visibles** : occurrences des surfaces exactes de référence dans
  les octets relus du TXT, et sous-compte plafonné par les occurrences
  exactement retrouvées à la lecture. Cette mesure est sensible à la casse,
  vérifie les limites alphanumériques, et ne distingue pas un homographe ou
  un pseudonyme ayant fortuitement la même surface. Une absence n'est pas
  une garantie de confidentialité.
- **Documents refusés, bloqués ou en revue** : pas d'export et pas de
  mesure de résidu (`null` lorsqu'une transcription existe). L'extraction
  partielle d'un document arrêté à une page bloquée n'est pas comparée à sa
  référence complète.
- **Restauration** : par rapport à la projection d'origine acceptée par le
  service, pas à une reconstitution des octets du PDF.

Le JSON ne contient ni texte, ni mention, ni sortie, ni chemin. Un code de
sortie non nul signale un échec technique, une divergence de restauration ou
l'absence totale d'export vérifié. Le taux de fuite reste une mesure, pas un
seuil d'acceptation calibré. Le workflow Windows expérimental exécute la sonde après validation du worker
et du runtime, et publie le seul JSON agrégé `m7-pdf-e2e-windows`.
Son résultat n'est positif que si au moins un document natif et un PDF OCR LPAC
ont été effectivement exportés et que les sorties produites correspondent à
l'aperçu et sont toutes restaurables à l'identique. Les résultats restent
ventilés : une campagne verte n'implique pas que les quatre PDF sont exportés.
Les tests Linux ne valident que les métriques et le refus explicite d'y
lancer le parcours natif.

```sh
cargo test --locked -p anonym-service --example m7_pdf_end_to_end
```

## Première exécution Windows vérifiée

[GitHub Actions 47772125208](https://github.com/XavBertrand/pseudocraft/actions/runs/47772125208)
a validé la compilation x64, la sonde et l’[archivage du JSON agrégé](https://github.com/XavBertrand/pseudocraft/actions/runs/47772125208/artifacts/16040830688)
sur `f3f3c9507434b1b0465a05e5c229a0e3c2bb232c`.

| Voie | PDF exportés | Restauration exacte | Mentions extraites | Surfaces de référence encore visibles |
|---|---:|---:|---:|---:|
| Native stricte | 1 | 1 | 2/2 | 1/2 |
| OCR via worker PDFium LPAC | 3 | 3 | 8/8 | 5/8 |
| Total | 4/4 | 4/4 | 10/10 | 6/10 |

CER : 0 erreur sur 444 caractères ; WER : 0 sur 79 mots
pour ces quatre fixtures. Les trois pages attendues sur la voie OCR ont
été rendues. Les quatre TXT relus concordent avec les aperçus produits,
et leurs révisions restaurent exactement la projection.

**PASS technique, pas PASS de confidentialité** : aucun des quatre exports
ne passe le contrôle des surfaces sur ce petit corpus. Les dix mentions
ont été lues, donc ces six signaux ne s’expliquent pas par une omission
d’OCR. Ce test n’identifie pas la catégorie de chaque signal et n’établit
pas les taux sur les dix documents privés ni sur l’export Markdown.
