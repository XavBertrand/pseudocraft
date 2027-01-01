# C11 — résolution documentaire : comparaison sur témoins injectés

Branche `research/pr57-gliner25-c11-local`. Bases comparées : `d0ea6dc` et
`c7ecdf060a54f683c23747df64fc034462528357`. La comparaison injecte les
mêmes observations fictives, ne charge pas de poids et ne réutilise pas
de dossier privé. Le candidat ne change ni les checkpoints, ni le
seuil neuronal, ni la liste des requêtes, ni les oracles existants.
VAL et TEST sont restés fermés.

## Mesures appariées

Format de chaque cellule : **lignes de revue / attributions automatiques
nominales / propositions confirmables / actions avec oracle de pureté**.
La dernière valeur suppose la confirmation des seules propositions
entièrement correctes d’après le témoin. Une confirmation de groupe peut
nécessiter plusieurs gestes de consultation, sélection et validation.
Les lignes obligatoires non confirmées restent en revue.

| Témoin | d0ea6dc | c7ecdf0 | Candidat |
|---|---:|---:|---:|
| 50 civilités féminines, nom seul | 50 / 0 / 0 / 50 | 50 / 0 / 0 / 50 | 50 / 0 / 1 / 1 |
| 40 civilités masculines, nom seul | 40 / 0 / 0 / 40 | 40 / 0 / 0 / 40 | 40 / 0 / 1 / 1 |
| 24 variantes de civilité, patronyme à particule | 48 / 0 / 0 / 48 | 48 / 0 / 0 / 48 | 24 / 0 / 1 / 1 |
| 100 formes compatibles et une civilité incompatible | 101 / 0 / 0 / 101 | 101 / 0 / 0 / 101 | 101 / 0 / 1 / 2 |
| Plusieurs membres d’une même famille | 6 / 3 / 0 / 6 | 6 / 3 / 0 / 6 | 6 / 3 / 0 / 6 |
| 100 noms complets et un membre mal typé | 101 / 0 / 1 / 2 | 101 / 0 / 1 / 2 | 1 / 100 / 0 / 1 |
| 5 fragments grammaticaux et un nom réel | 5 / 1 / 0 / 5 | 5 / 1 / 0 / 5 | 0 / 1 / 0 / 0 |

Le cas 100+1 mal typé montre le gain d’automaticité : les deux références
laissaient 101 lignes, même si elles pouvaient proposer un groupe ; le
candidat produit 100 substitutions automatiques et une seule revue.
Pour un patronyme seul, il n’y a pas d’automaticité sans ancre unique :
la réduction de charge vient d’une vraie proposition à confirmer.
Le témoin familial maintient les reprises ambiguës en revue.

Dans les **7/7 simulations d’export** avec décisions neutres pour les
lignes restantes, toutes les mentions sensibles attendues sont couvertes
et la restauration TXT est exacte octet par octet. Aucune fusion
automatique incorrecte n’a été observée sur ces témoins. Sur les cinq
fragments explicitement à préserver, cinq étaient touchés dans chaque
référence et aucun avec le candidat. Une occurrence non nominative
n’est pas déprotégée par simple défaut de reconnaissance : le garde exige
la preuve grammaticale exacte, revérifiée, sans protection concurrente.
Les tests séparés vérifient également une vraie répétition de nom oubliée,
le maintien des IBAN et la confirmation de groupes/restauration.

### Temps de préparation Rust (ms)

Une passe non optimisée par témoin après amorçage des règles. Durées
indicatives soumises à la charge de la machine, pas un benchmark CPU
Windows, ni une mesure d’inférence ou de gestes.

| Témoin | d0ea6dc | c7ecdf0 | Candidat |
|---|---:|---:|---:|
| 50 civilités féminines, nom seul | 38.3 | 36.6 | 33.2 |
| 40 civilités masculines, nom seul | 13.2 | 15.5 | 15.4 |
| 24 variantes de civilité, patronyme à particule | 9.5 | 9.7 | 11.2 |
| 100 formes compatibles et une civilité incompatible | 29.4 | 31.8 | 34.1 |
| Plusieurs membres d’une même famille | 3.5 | 4.1 | 4.1 |
| 100 noms complets et un membre mal typé | 48.3 | 54.2 | 59.7 |
| 5 fragments grammaticaux et un nom réel | 4.0 | 4.1 | 8.0 |

## Tableau de conformité

| Exigence | Implémenté / testé ici | Reste à qualifier |
|---|---|---|
| P0 : résolution documentaire | Promotion des membres indépendamment corroborés, motifs locaux isolés, vetos globaux conservés ; tests homonymes, rôles courts et famille | Rappel des ancres et gains sur documents inédits ; pas de fusion automatique à partir du seul patronyme |
| P0 : civilité + patronyme | Sous-groupes proposés, variantes et particules, sélection collective explicite, contre-exemples de titulaires distincts | Gestes et effort de lecture dans WebView2 réel |
| P0 : reconstruction générale | Prénom + patronyme typés, civilité détachée, particules, Unicode, et retour de ligne uniquement s’il est compatible ; prépositions, négation et coordination préservées sur les structures testées. Candidats contradictoires ou zones mixtes maintenus en protection/revue | Structures inédites, OCR et colonnes ; ce n’est pas une analyse syntaxique générale |
| P1 : hypothèses C11 | Décisions à partir des hypothèses non tronquées ; conservation bornée des hypothèses et des liens exacts de reconstruction côté diagnostic ; test d’invariance trace activée/inactive | Pas de récupération des observations que le décodeur n’a jamais émises |
| P1 : filtre contextuel | Fonctions/fragments, relations familiales, pronoms, prépositions et repères dans des contextes explicites ; vrais noms, particules et identifiants en contre-exemples | Contextes non couverts laissés en revue, pas de stoplist globale |
| P1 : JSON | Agrégats inchangés ; mode détaillé explicite et local (OFF par défaut), géométrie, scores, raisons, groupes et vetos, choix et masques du plan Rust validé, ajouts du garde avec ancre représentative | Ne prouve pas à lui seul la publication ni chaque interaction humaine ; motifs internes non exposés pour toute promotion automatique |
| P2 : qualification | Rust sans modèle, React/Vite, vérification des commandes/capacités Tauri, rejouabilité sur les deux SHA de référence, couverture et restauration synthétiques. | Essai Windows/DPAPI et WebView2 natifs réels, M7 et mesures sur DEV ou dossier pilote non exécutés ici. L’objectif <50/<20 n’est **pas mesuré**. |

## Reproduire sans données privées

```bash
cargo test --locked -p anonym-core --features nemo-c11,nemo-replay,identity-diagnostics --lib
cargo run --locked -p anonym-core --features identity-diagnostics --example c11_nominal_witness
cd apps/desktop && npm ci && npm test && npm run build && npm run check:tauri
```

Sous Windows, relancer le témoin d’export et de restauration avec les
prérequis du dépôt :

```powershell
cargo test --locked -p anonymapp --features s2-portable exact_group_confirmation_uses_scoped_members_and_restores_after_reopening
```

En revue S2, ouvrir **Diagnostic local de la revue**. Le JSON partagé doit
être la version agrégée. La version détaillée contient des positions et
des liens documentaires, sans noms ni alias ; elle doit rester sur le
poste autorisé. Pour les ajouts du garde, enregistrer après validation
du plan et avant la publication. Comparer les deux builds à entrée,
modèle et historique identiques, et compter à part les occurrences,
les confirmations, les gestes et l’export réel.
