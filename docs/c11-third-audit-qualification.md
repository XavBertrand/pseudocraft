# C11 — Qualification ciblée du troisième audit

Base comparée : `053d02d07c2a73227044a632619f1b0bd140ae89`. Le candidat reste
sur la branche de recherche `research/pr57-gliner25-c11-local`.

## Correctifs ciblés

- **Attribution de patronyme.** Une civilité reste un indice, pas une preuve
  d’identité face à une relation écrite non résolue. Le résolveur sépare
  corroboration de rôle, contradiction dans un cadre identifié, rôle
  indéterminé et conflit entre composantes nominales. Le chemin avec un seul
  titulaire historique/documentaire ne contourne plus ce contrôle. Un veto
  local maintient l’occurrence en revue sans invalider les autres reprises
  dont la preuve reste valable.
- **Portée du rôle.** Les champs courts (`Père :`, `Fils :`, etc.) sont
  rapprochés d’une ancre établie dans le même cadre documentaire. Les en-têtes
  explicites `Foyer : …` ou `Relation : …` délimitent des cadres distincts,
  même si le libellé est répété. Sans en-tête reconnu, la comparaison se limite
  aux champs structurés implicites du document ; un rôle différent ou un
  possessif local sans référent établi ne suffit pas à attribuer un titulaire.
  Un rôle n’est ni une propriété universelle d’une personne, ni une preuve
  permettant d’exclure un homonyme de même civilité. Ce mécanisme borné ne
  résout pas la coréférence familiale en texte libre.
- **Revue.** Les occurrences vetoées ne sont pas incluses dans une sélection
  groupée, même quand les autres membres peuvent être traités ensemble. Les
  diagnostics locaux distinguent ces causes avec des valeurs structurées
  sans texte source. Les validations Rust de préparation, de confirmation et
  d’export n’ont pas été assouplies.
- **Effort.** Les mentions en attente, regroupables sans sélection explicite,
  à sélectionner ou isolées, et les vérifications Rust apparaissent
  séparément. Les propositions concurrentes ne comptent pas deux fois une
  mention. Pour 50 occurrences, un groupe standard disjoint donne 1 dans les
  deux estimations ; un groupe à sélection explicite donne 1 en borne basse
  et 50 dans le scénario prudent. Avec des groupes qui se recouvrent, la
  borne basse divise la couverture unique de chaque composante par la taille
  de son groupe maximal (arrondi supérieur) : elle peut être inatteignable.
  Aucun de ces compteurs ne mesure des gestes, une lecture ou une correction.

## Oracle complémentaire

Les anciens témoins et leur oracle sont inchangés. Le nouveau banc injecte des
observations fictives et distingue :

- `MustLink(owner)` : rapprochement avec l’ancre exacte du titulaire attendu,
  par groupe du plan, puis comparaison du pseudonyme attendu aux octets
  réellement émis. Un patronyme court doit reprendre le patronyme de l’ancre.
- `MustAbstain` : aucune attribution automatique et maintien de la mention en
  revue initiale.
- `MustProtect` : remplacement vérifié après export.
- `MustPreserve` : aucun remplacement n’empiète sur la plage (dont civilités).

Les contrôles de paires fusionnées/fragmentées ne portent que sur les mentions
à titulaire connu qui ont été attribuées. Le compteur `MustAbstain` couvre
séparément les attributions interdites que l’ancien oracle ne pouvait pas
détecter. Le banc utilise une décision explicite de test après la mesure du
plan initial pour vérifier l’export et la restauration ; cela ne signifie pas
qu’un utilisateur peut exporter une revue incomplète.

## Résultats appariés

| Indicateur, 12 nouveaux témoins | 053d02d | Candidat |
| --- | ---: | ---: |
| Témoins entièrement conformes | 4/12 | 12/12 |
| Attributions automatiques correctes | 124 | 124 |
| Attributions incorrectes sur les mentions à titulaire connu | 0 | 0 |
| Attributions automatiques interdites sur `MustAbstain` | 8/10 | 0/10 |
| Abstentions injustifiées sur les mentions à titulaire connu | 0 | 0 |
| Paires fusionnées à tort / fragmentées à tort | 0 / 0 | 0 / 0 |
| Lignes de revue initiales | 2 | 10 |
| Mentions sensibles couvertes après export | 146/146 | 146/146 |
| Plages à préserver touchées / pseudonymes différents de l’attendu | 0 / 0 | 0 / 0 |
| Restaurations exactes | 12/12 | 12/12 |

Les huit lignes de revue supplémentaires correspondent aux huit attributions
interdites retirées. Sur le témoin 100+1, 100 reprises corroborées et leurs
deux ancres restent automatiques ; seule la reprise contradictoire demande
une revue. Les onze sorties de l’ancien benchmark restent identiques hors
chronométrage, comparées au SHA de base.

## Validation et reproduction

```bash
cargo test --locked -p anonym-core --features nemo-c11,nemo-replay,identity-diagnostics \
  --lib --example c11_nominal_witness --test final_export_guard \
  --test pr57_group_confirmation --test s2_automatic_pseudonyms \
  --test repeated_mentions --test iban_malformed_field
cargo run --locked -p anonym-core --features identity-diagnostics \
  --example c11_nominal_witness -- --family-oracle
cargo run --locked -p anonym-core --features identity-diagnostics \
  --example c11_nominal_witness
(cd apps/desktop && npm ci && npm test && npm run build && npm run check:tauri)
```

Pour reproduire la mesure historique, appliquer uniquement les ajouts du
benchmark (`crates/anonym-core/examples/c11_nominal_witness.rs` et le nouveau
module voisin) sur un checkout séparé de `053d02d`. Exécuter avec
`--family-oracle --report-baseline` pour afficher les erreurs de l’ancienne
version sans arrêter la collecte. Le test et le mode candidat exigent que
tous les témoins passent.

Exécutés : 190 tests Rust (146 unitaires, 43 tests d’intégration et un test
du nouvel exemple), aucun échec ; un test ACC V2 déjà ignoré et nécessitant
les captures épinglées n’a pas été exécuté. Quatre tests de sérialisation ont
également passé dans un banc isolé utilisant le module de diagnostic réel
avec le workspace simulé. Frontend : 129 tests, build TypeScript/Vite, puis
contrôle de cohérence des 38 commandes Tauri. Aucun runner Windows lancé.

Périmètre : Linux, Rust 1.95.0 et Node 24, données entièrement fictives,
aucune inférence ni ouverture de VAL/TEST. N0, C11, leurs poids/seuils et les
requêtes S2 n’ont pas changé. Aucun document réel, Windows/WebView2, DPAPI, M7
ou mesure sur l’environnement utilisateur n’a été qualifié par cette passe.
