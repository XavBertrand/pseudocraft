# M6C.4 : qualification du diagnostic PDFium confiné

Ce banc de recherche ne change ni l'import utilisateur ni la projection pseudonymisable. Il est destiné à comparer la voie stricte PDFCraft à l'inventaire **diagnostic** du worker LPAC, sans inférer qu'un fichier ouvert, qu'une page classifiée ou qu'une ligne extractible représente une extraction sûre et exhaustive.

## Corpus public généré à la demande

| Lot | Documents | Pages natives | Pages scannées | Pages mixtes |
| --- | ---: | ---: | ---: | ---: |
| M6A principal | 11 | 7 | 5 | 0 |
| M6A difficile | 4 | 2 | 2 | 0 |
| Extensions M6C.4 | 5 | 4 | 1 | 1 |
| Lot indépendant d’orientation | 5 | 5 | 0 | 0 |

Les cas M6C.4 ajoutent une CropBox non triviale, un `/Rotate 90` (distinct d'une image physiquement tournée), deux Form XObjects avec transformations imbriquées, une page avec table native et annexe raster, et un PDF de deux pages (native puis scannée). La vérité terrain des pages M6A reprend leurs générateurs. Ne pas traiter les PDF M6A ou les extensions générées sur le même moteur comme du corpus de réception indépendant.

L’itération orientation rejoue les 20 PDF d’origine séparément des 5 PDF indépendants. Ceux-ci portent une table asymétrique et combinent /Rotate, un CropBox décentré, une translation et une échelle non uniforme. Quatre quarts de tour doivent restituer l’ordre auteur et les valeurs ; une valeur tournée localement impose l’abstention sur la grille. La CI exige un score sur toutes les pages et zéro valeur numérique incorrecte ou supplémentaire dans toute cellule émise. Le rapport Windows initial est figé au commit mesuré, sans compter le lot nouveau dans son dénominateur.

La vérité terrain contient les cellules, des montants numériques distinctifs et les fragments textuels des **tables**, pas une transcription manuelle exhaustive du reste d'une page. Les fichiers proviennent exclusivement du générateur autonome ; aucun document fourni par un utilisateur ne fait partie du protocole.

## Reproduire

Depuis la racine du dépôt. Python et ses dépendances sont réservés au banc de test, jamais à PseudoCraft.

```bash
python -m pip install -r research/layout-md/m6c4/requirements.txt
cargo build --locked -p anonym-service --example native_table_qualification
python research/layout-md/m6c4/benchmark.py --baseline-cli target/debug/examples/native_table_qualification
```

Sous Windows, le parcours de diagnostic attend le binaire Rust de qualification et le répertoire d'assets de qualification de PDFium (voir [construction du worker LPAC et du diagnostic](../../../docs/pdfium-geometry-diagnostic.md)). Passer leurs chemins réels :

```powershell
python research/layout-md/m6c4/benchmark.py --cli <EXE_DIAGNOSTIC> --assets <ASSETS_PDFIUM>
```

`--aggregates-only` ne génère jamais de Markdown. Dans GitHub Actions, `--score-cli` envoie au banc Rust la vérité terrain des seules fixtures créées et vérifiées par le pilote. Les grilles, fragments et valeurs sont comparés en mémoire ; seuls les comptes sont émis. Le scoreur n’écrit aucun rapport de transcription. Il associe les tables par recouvrement du rectangle (IoU ≥ 0,5 et association unique), et vérifie ensuite ancres, spans et contenu. Les tableaux manquants sur pages mesurées, les géométries émises non appariées, et les pages non mesurées restent distincts. Un fragment est compté comme conservé si la ligne de référence reste présente après normalisation NFC des espaces, même hors grille ; une valeur n’est comptée bien associée que dans sa cellule de vérité terrain.

Le script fabrique et vérifie lui-même les PDF dans un répertoire temporaire, il n'accepte **aucun chemin de document**. Il demande au diagnostic un Markdown local, exclusivement pour ce corpus fictif, le lit pour calculer des comptes, et le supprime avec le répertoire temporaire. Il n'affiche jamais la transcription, les chemins ni stderr. Sans CLI Windows confiné utilisable, n'exécuter que la référence PDFCraft ; un test Python réussi ne qualifie ni le DLL ni LPAC.

Pour inspecter les fixtures localement, `python research/layout-md/m6c4/fixtures.py <DOSSIER_TEMPORAIRE>` (ne pas ajouter les PDF générés au dépôt).

## Référence réellement mesurée

[Comparatif Linux PDFCraft](baseline-linux.json) : **0/11** PDF du lot M6A principal, **0/4** du lot difficile et **0/5** des extensions admis. Tous donnent `unsupported_profile`, donc **0/22** pages atteignent la vue tabulaire par cette voie. Mesure Linux x86_64, Rust 1.95.0, exemple `native_table_qualification` en debug sur la base de travail M6C.4 issue de `27ba5e2` ; ce n'est pas le comportement de la voie Windows/OCR.

Les mesures locales détaillées Windows restent séparées : un test Rust positif de confinement ou un rapport agrégé CI ne mesure pas à lui seul l'ensemble des caractères, des cellules et de leur contenu. Un diagnostic qui échoue sur tous les PDF sort en erreur et imprime seulement les statuts/raisons statiques.

## Indicateurs et limites

- **Admission PDFCraft** = extraction native acceptée par la voie stricte. Pour le diagnostic, **document examiné** = réponse agrégée `ok`; catégorisation, statut `structured`, `literal` ou `unavailable`, preuve de texte et cellules inconnues sont rapportés séparément. N'attribuer aucun gain de pseudonymisation à ces compteurs.
- **Grille exacte** = dimensions et ancres de toutes les cellules (spans inclus). **Cellule exacte** = bonne ancre, texte normalisé NFC/espaces exact ou état « vide » attesté. Plusieurs grilles sont appariées à partir des fragments texte, pas des coordonnées (la sortie Markdown ne les expose pas). Les configurations ambiguës demandent une vérification d'association distincte.
- **Nombre bien affecté** = quantité exacte présente dans la bonne cellule ; la tokenisation traite signes moins et espaces de groupement. Un mauvais nombre dans une grille peut être une erreur de transcription, de segmentation ou d'affectation. Un nombre conservé seulement dans le texte littéral n'est jamais crédité à une cellule.
- **Conservation** = multiensemble des fragments textuels exacts et des mots attendus dans les cellules ou dans le repli littéral. Un fragment de vérité terrain est une ligne logique du générateur, pas nécessairement un morceau capturé identiquement par PDFium. Une segmentation différente peut baisser le taux de fragments sans perte de mots. Les fragments inconnus ou OCR absents doivent rester signalés, pas comptés comme texte vide.
- Les scores d’exactitude proviennent du comparateur Rust en mémoire en CI ou du mode Markdown local. Les dénominateurs de qualité et le nombre de tableaux attendus sur les pages non mesurées sont publiés séparément. Un scan sans OCR n'est pas une perte silencieuse si le résultat reste indisponible : ce diagnostic ne lance pas l'OCR. Le texte de l'annexe raster de la page mixte est lui aussi une ancre non attendue de l'extraction native seule, conservée comme référence pour M6D.
- Les temps sont ceux du diagnostic par document, pas de l'application complète. Le p95 par cohorte est descriptif sur un si petit lot. Le banc relève, si l’API système répond, CPU utilisateur/noyau et pic du working set du processus CLI seul. La mémoire et le CPU propres au worker LPAC et la performance Windows 11 interactive restent à mesurer séparément.
- Pas de vrai PDF, de résultat de restauration, d'image ou d'artefact binaire produit par ce banc. Ne pas utiliser de données privées dans la CI.

### Précision de la grille IPC

Le worker part du même point entier `q ∈ [0, 100000]` issu de PDFium. Le prototype Linux sérialise `q/100000` avec cinq décimales, le protocole Windows envoie `q` directement. Le test exhaustif du worker vérifie l’égalité en `f64` pour les 100 001 coordonnées possibles : aucune nouvelle quantification. Le pas est de 0,04096 pt à la largeur maximale admissible de 4096 pt. Le demi-pas d’arrondi préexistant vaut au plus 0,02048 pt (0,00723 mm) par axe, ou environ 0,00149 mm sur la hauteur A4. Cette borne porte sur la grille relativement à la position calculée par PDFium, pas sur la justesse physique des boîtes ou des associations.

## Qualification des rectangles et suite du produit

Le lot séparé `M6C.4-filled-rectangles` comprend une grille dense dont les segments bruts excèdent le plafond IPC et une grille après rotation/recadrage (positifs), ainsi que styles incompatibles, fusion sans preuve, surpeinture, clip, formulaire et lignes espacées (abstention attendue). La CI ne doit émettre ni grille non appariée ni valeur numérique erronée. Les lots précédents restent le contrôle de non-régression.

Les essais M6D attendent la validation et la fusion de la PR #26. La suite doit privilégier une intégration unique : géométrie d’abord, SLANet+ seulement sur les régions non résolues, texte natif positionné prioritaire et OCR existant en relecture ciblée. Le modèle propose une topologie, jamais du texte. En cas d’incertitude, conserver le texte, sa provenance et un avertissement. Pas de nouveau détecteur lourd sans besoin mesuré. Objectif suivant : mettre un premier Markdown structuré pseudonymisé à l’épreuve dans l’interface, sans raccourci sur la protection ou la persistance de la révision.
