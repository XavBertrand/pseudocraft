# Attribution automatique des noms établis avec S2

La cible est `develop` à `5c77d137caa3909d8e565eeed4e5fa2a2608487f`. Le
changement intervient après l’arbitrage NeMo. Un titre civil adjacent ancre
un nom complet, et le rapprochement historique décide si des graphies
différentes peuvent partager un propriétaire. Un titre inclus dans la
détection reste en clair. Les titres contradictoires, les noms coordonnés,
les mentions partielles et les conflits avec le dictionnaire restent en
revue. Le générateur et les contrôles d’export et de restauration existants
s’appliquent aux noms promus. Les organisations continuent d’emprunter les
voies d’attribution et de revue existantes.

Le même test a mesuré les deux comportements en local à partir de la capture
publique ACC V2 figée, avec des dossiers vierges et la même graine. Pour le
bras de référence, l’entrée NeMo de `detect_with_history` a été compilée
depuis `5c77d13`, sans appeler le nouvel étage d’attribution. Le test vérifie
les empreintes de la capture, des six TXT et des annotations. Il mesure les
propositions préparées, pas des exports complets des six dossiers.

| Dossier | Décisions en attente, develop → candidat | Propositions automatiques de personnes, develop → candidat | Paires de même propriétaire proposées par le candidat |
| --- | ---: | ---: | ---: |
| ACC-01 | 241 → 203 | 0 → 38 | 538 |
| ACC-02 | 360 → 248 | 0 → 112 | 3 224 |
| ACC-03 | 147 → 147 | 0 → 0 | 0 |
| ACC-04 | 5 → 5 | 0 → 0 | 0 |
| ACC-05 | 7 → 7 | 0 → 0 | 0 |
| ACC-06 | 6 → 6 | 0 → 0 | 0 |
| Total | 766 → 616 | 0 → 150 | 3 762 |

Les 150 propositions correspondent à des plages sensibles exactes avec un
propriétaire annoté. Aucune paire attribuée automatiquement ne réunit des
propriétaires distincts et aucune plage promue ne touche une annotation à
préserver. Des témoins distincts vérifient l’écriture, les répétitions,
le masquage d’un courriel, la préservation des dates d’audience et des montants,
et la restauration exacte après réouverture du dictionnaire.

Avec la capture matérialisée par `benchmarks/core-v2/run.py` :

```sh
PSEUDOCRAFT_IDENTITY_REPLAY="$PWD/target/core-v2" cargo test --offline --locked \
  -p anonym-core --features serde_json/float_roundtrip \
  --test s2_automatic_pseudonyms measure_automatic_people_on_public_panel -- --ignored --nocapture
```

Le test hors ligne complète les contrôles Windows, REG-04 et confidentialité
en CI. Il ne valide pas à lui seul une distribution produit.
