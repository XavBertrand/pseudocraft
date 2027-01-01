# Socle fonctionnel permanent · TXT et identités

Le panel v1 contient sept TXT fictifs. Il réutilise les sources balisées et les
annotations versionnées des corpus juridiques existants. Les générateurs
reproduisent les TXT et leurs oracles octet pour octet. Les trois fixtures TXT
courtes et leurs oracles exécutables restent à leurs emplacements historiques.

| Témoins synthétiques | Comportement attendu | Qualification existante |
| --- | --- | --- |
| [Fixtures TXT courtes](../../tests/fixtures/txt-regression/) | Une attribution cohérente sur les répétitions, une décision pour le patronyme partagé, une organisation stable, des identifiants protégés et aucun changement collatéral | [Assertions Rust](../../crates/anonym-core/tests/txt_regression_corpus.rs) |
| [Variantes, homonymes et historique](../../crates/anonym-core/tests/txt_kernel.rs) | Réutilisation du prénom reconnu et de l’alias d’organisation, pas de fusion quand les preuves se contredisent, intégrité des références métier | [Répétitions](../../crates/anonym-core/tests/repeated_mentions.rs), [attribution et restauration historique](../../crates/anonym-core/tests/txt.rs), [garde d’export](../../crates/anonym-core/tests/final_export_guard.rs) |
| [ACC-01 à ACC-06](../legal-fr-acceptance-v2/) | Comparer les propriétaires certains et protéger les mentions dont le propriétaire est ambigu. Vérifier les invariants juridiques, les substitutions émises et la restauration après réouverture. ACC-01 à ACC-03 représentent 22 à 24 pages et couvrent des répétitions éloignées, plusieurs formes et des homonymes exacts. | [Harnais natif et critères](../legal-fr-acceptance-v2/QUALIFICATION.md), [comparateur](../legal-fr-acceptance-v2/compare.py) |
| Revue graphique sur témoins courts et ACC-02 | Afficher les flèches des substitutions actives, vérifier les rattachements et les refus. Compter les gestes effectivement déclenchés dans WebView2 et vérifier le résultat de l’export. | [Flèches](../../apps/desktop/src/components/IdentityExportMap.test.tsx), [édition](../../apps/desktop/src/components/IdentityDirectEditing.test.tsx), [parcours natif](../legal-fr-acceptance-v2/run-webview-ci.ps1) |
| [REG-04](../legal-fr-synth/sources/reg.json) | Protéger les deux positions critiques, préserver la formule métier et vérifier la restauration exacte. Une position critique a historiquement échoué, puis a été protégée dans les runs Windows de la PR #52. | [Contrôle natif indépendant](../../scripts/test-nemo-s2-native.ps1), [qualification S2](../../docs/nemo-s2-windows-qualification.md) |

## Rejouer le socle

Depuis la racine du dépôt, avec Python 3.12. Le dossier de sortie doit être neuf
et réservé aux artefacts locaux. Sans `--out`, la commande vérifie le corpus et
imprime le rapport de compteurs et d’empreintes sur la sortie standard.

```sh
python3 -B benchmarks/functional-baseline/corpus.py --out target/functional-baseline
cargo test --locked -p anonym-core --test txt --test txt_kernel --test txt_regression_corpus --test repeated_mentions --test final_export_guard
npm --prefix apps/desktop run test -- src/components/IdentityExportMap.test.tsx src/components/IdentityDirectEditing.test.tsx src/components/ReviewLayout.test.tsx
```

[expected.json](expected.json) fige les textes, les annotations et les
dénominateurs pour chaque document. Une paire est formée de deux occurrences
sensibles de propriétaire certain au sein du même document. « Graphies
différentes » compare les surfaces UTF-8 exactes. Les mentions ambiguës gardent
leur obligation de protection et sont exclues des comparaisons de propriétaires.
Les cas ACC disposent d’annotations exhaustives. Pour REG-04, le contrôle porte
sur les positions et l’invariant annotés.

La validation du panel contrôle les entrées. Les comparaisons de qualité et
les contrôles d’export restent ceux du harnais natif et du parcours Windows.
Le workflow d’acceptation v2 exécute la validation du panel et les contrôles
produit existants. Les tests de composants utilisent des données synthétiques
contrôlées. La mesure des gestes sur le produit s’effectue dans WebView2.
Les contrôles M7 et REG-04 restent indépendants et leurs verdicts s’appliquent.

Pour la future comparaison des résolveurs, conserver les sept couples TXT/JSON
et leurs empreintes. Soumettre des observations neuronales identiques à chaque
résolveur. Garder les annotations hors des entrées du moteur et comparer les
liens automatiques, les propositions, les décisions restantes et les
substitutions émises à leurs étapes respectives. Compter les paires non
observées avec les dénominateurs du panel. Archiver les comptes et les
empreintes, les versions et le profil d’exécution. Tout rejeu de
`name_recovery` avec inférence supplémentaire doit être mesuré séparément.

Le [rejeu de consolidation des identités](identity-consolidation.md) utilise les
six TXT ACC et leurs observations S2 figées. Il ajoute des témoins Rust pour
les bornes nominatives, les homonymes, le rattachement confirmé et le maintien
du blocage d’export sur une obligation restante. REG-04 reste un contrôle
indépendant.
