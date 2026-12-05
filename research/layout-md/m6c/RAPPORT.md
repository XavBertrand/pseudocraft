# M6C : qualification de la reconstruction native

## Périmètre

M6C ajoute une vue tabulaire interne et passe le contrat Rust en version 2, sans modifier la projection ni son ordre, la pseudonymisation, la persistance, le rendu des exports ou l’interface. Les blocs et la projection UTF‑8 restent complets. L’absence de grille ne permet pas de supprimer les données. Aucun changement de PDFium, de son IPC ou de LPAC, aucun nouveau modèle et aucun PDF privé.

| Source | Preuve disponible | Décision |
| --- | --- | --- |
| PDFCraft, profil Skia déjà strictement admis | Quadrilatères natifs vérifiés ; traits noirs orthogonaux entièrement dans le clip, issus de l’opération de tracé existante ; repère affiché commun | Grille testable si les axes et cellules sont cohérents. |
| PDFCraft, autres profils natifs | Glyphes et séparateurs déjà disponibles, parfois avertissement d’alignement ; pas de traits attestés par ce chemin | Texte littéral ; pas de cellule promue sur un alignement. |
| Trait coloré/incomplet/rogné, document non supporté dans la voie native | Géométrie potentiellement trompeuse | Aucun élargissement de l’admission ni des opérateurs ; conserver le comportement antérieur. |
| PDFium confiné, PDF scanné, mixte | Le worker n’expose pas les traits natifs dans le protocole actuel ; pas de preuve ajoutée ici | Parcours inchangé. Pas de repli PDFium hors confinement. |

Le relevé des traits est séparé des rectangles d’occlusion utilisés par le préflight existant. Une preuve douteuse invalide le relevé, pas l’extraction. Le solveur borne les segments, axes, cellules et travail ; il sépare les groupes de traits connexes, vérifie les bords, exige une inclusion unique des fragments et rejette les bordures partielles, les recouvrements et les fusions non rectangulaires. Deux fragments chiffrés séparés par un espace de mot restent indivisibles pour l’affectation, sans prouver une fusion. Une absence de trait ne prouve pas une fusion : un fragment natif doit corroborer le passage à travers la séparation absente. Une cellule sans fragment est `Empty` uniquement pour le texte natif visible qualifié, pas pour tout contenu possible, sinon `Uncertain`. La structure de plusieurs pages n’est pas raccordée par présomption.

## Validation

Le [lot indépendant](HOLDOUT.md), préparé et figé avant son exécution sur le solveur, teste **les géométries d’entrée**, pas la capacité des moteurs à extraire ces géométries d’un PDF réel. [Vérité terrain](holdout.json), SHA‑256 `abbe188536dfa10476593780672d7352a5a4d4ecb24477005c6beac1f9b91029`. L’exemple Rust ne reçoit aucun texte ni résultat attendu dans son solveur, uniquement traits, coordonnées, identifiants de fragments et état de couverture. Le contrôle diffère de la seule présence de mots.

| Indicateur | Sur les grilles émises | Sur tout le lot |
| --- | ---: | ---: |
| Topologies exactes | 4/4 | 4/5 |
| Cellules, contenu et état exacts | 16/16 | 16/22 |
| Valeurs numériques dans la bonne cellule | 3/3 | 3/5 |
| Fragments conservés (grille ou repli) | — | 37/37 |
| Faux tableaux, mauvaises associations numériques émises, fragments perdus ou dupliqués | 0 | 0 |

Six cas sur sept correspondent exactement à la vérité terrain. Le septième contient un véritable en-tête fusionné et une fusion verticale, mais aucun fragment ne franchit la séparation manquante. Sans preuve supplémentaire, **la grille est refusée**, mais ses six fragments, dont deux montants, restent présents dans le texte. Ce n’est pas un succès de reconstruction. Un contrôle distinct avec texte débordant réellement dans le même rectangle valide une fusion horizontale ; le même contrôle avec un petit tronçon de bordure ou sans fragment corroborant doit s’abstenir. Le négatif sans bordure reste du texte.

Les tests d’intégration passent par l’extraction PDFCraft réelle sur un PDF Skia synthétique avec les mêmes octets projetés avant/après, avec deux lignes de texte dans une cellule et une cellule vide. Un trait blanc ou interrompu et les alignements seuls ne publient pas de grille. Le test du repère PDF avec crop/rotation est distinct du cas déjà normalisé de l’échantillon indépendant.

**Rejeu M6A :** sur les 11 documents principaux et les 4 difficiles générés par M6A, le chemin natif strict refuse les 15 (`UnsupportedProfile`). Ce rejeu mesure l’admission du chemin produit, et non le rappel de l’algorithme de grille. Les bons scores M6A venaient d’un autre chemin expérimental avec davantage de données disponibles. Ce résultat expose la limite principale de M6C : il ne généralise pas encore la reconstruction aux PDF natifs traités par le worker PDFium, ni aux PDF scannés. Ne pas assouplir les protections pour faire disparaître ce résultat.

## Coût mesuré

Rust 1.95.0 en release, Linux x86_64, AMD EPYC 9V74, neuf CPU logiques visibles. Chaque cas est mesuré 256 fois, après un appel de chauffe. Maximum des médianes par cas : **3.68 µs** ; maximum des p95 par cas : **7.24 µs**. Pic RSS du processus de test : **3.17 Mio** (VmHWM). Cela ne couvre ni l’extraction PDF, ni l’application, ni Windows. [Mesures détaillées](results-linux.json).

## Reproduire

Depuis la racine :

```bash
cargo test --locked -p anonym-core -p anonym-service --features anonym-service/ocr-preview
cargo clippy --locked -p anonym-core -p anonym-service --features anonym-service/ocr-preview --all-targets -- -D warnings
cargo run --release --locked -p anonym-service --example native_table_qualification -- --holdout > predictions.json
python research/layout-md/m6c/score.py predictions.json --gate safety
python research/layout-md/m6c/score.py predictions.json
```

La commande sans `--gate safety` signale la grille légitime non reconstruite. Sous PowerShell, privilégier `Set-Content -Encoding utf8NoBOM` si la redirection ne produit pas de l’UTF‑8. Pour refaire le rejeu PDF M6A, générer ses PDF synthétiques avec `corpus.py` et `stress.py`, puis les passer à l’exemple avec `--native`. Ne pas y fournir de PDF privé pour la CI.

## Suite

Le gain est réel pour les grilles natives déjà admises avec preuves. Pour généraliser aux autres PDF natifs, mesurer d’abord l’apport d’un inventaire de traits et de texte positionné derrière le **worker PDFium confiné**, dans une PR d’IPC séparée et avec qualification Windows. Ne pas certifier les tableaux sans bordures sur de simples alignements. M6D reste le lot raster/deskew avec évaluation ciblée de SLANet+. M6E.0 gardera l’instantané pseudonymisé scellé avant activation du Markdown, y compris le réexport après suppression du PDF source et redémarrage.
