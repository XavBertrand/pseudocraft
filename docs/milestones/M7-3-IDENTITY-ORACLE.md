# M7.3 · Où naissent les conflits d’identité ?

## Ce que fait réellement le résolveur

1. **Arbitrage des mentions.** `resolve_seeds` élimine les chevauchements
   et ne substitue une proposition englobante à un fragment accepté que
   lorsque ce fragment est unique, de même catégorie, issu du modèle et
   corroboré. Un rejet ne prouve pas une erreur. Les 99 rejets du document
   réel ne sont pas 99 identités mal résolues.
   [Code figé](https://github.com/XavBertrand/pseudocraft/blob/d1c55a640027015b20840e253306ca3e1caf434b/crates/anonym-core/src/txt/detection.rs#L585-L752)
2. **Propagation.** Le moteur crée des propriétaires depuis les mentions
   complètes, puis associe aux graphies courtes différentes preuves
   d’emploi : rôle, proximité, titre, historique, etc. Les contraintes
   s’appliquent à l’occurrence. Un même prénom ou patronyme court peut
   renvoyer à plusieurs propriétaires. Si deux liens locaux de graphie
   courte identique donnent des propriétaires différents, une garde
   documentaire peut revenir sur les liens et demander une revue.
   [Filtre local](https://github.com/XavBertrand/pseudocraft/blob/d1c55a640027015b20840e253306ca3e1caf434b/crates/anonym-core/src/txt/detection.rs#L1579-L1673) ·
   [Arbitrage des formes courtes](https://github.com/XavBertrand/pseudocraft/blob/d1c55a640027015b20840e253306ca3e1caf434b/crates/anonym-core/src/txt/detection.rs#L1733-L1855)
3. **Construction du plan de revue.** Pour une mention déjà en revue,
   des propriétaires de même catégorie peuvent remonter via la graphie,
   au-delà des preuves qui rendaient un propriétaire applicable localement.
   Le plan combine aussi les correspondances exactes du dictionnaire et les
   choix déjà enregistrés, déduplique les propriétaires et vérifie qu’un
   pseudonyme existe. **« Compatible » signifie ici compatible avec les
   affectations du plan, pas corroboré pour cette occurrence.** La présence
   de plusieurs candidats peut déclencher `identity_conflict` même si
   certains ne sont pas marqués compatibles.
   [Revendications finales](https://github.com/XavBertrand/pseudocraft/blob/d1c55a640027015b20840e253306ca3e1caf434b/crates/anonym-core/src/txt/detection.rs#L1932-L1939) ·
   [Plan de revue](https://github.com/XavBertrand/pseudocraft/blob/d1c55a640027015b20840e253306ca3e1caf434b/crates/anonym-core/src/txt/pseudonyms/review_assignments.rs#L128-L212)

Ces mécanismes rendent plausible une propagation de l’ambiguïté d’une
occurrence aux autres. Le total de 271 conflits est un signal fort pour
investiguer, pas la preuve que 271 rapprochements sont injustifiés.
Le diagnostic TXT ouvre une session neuve : il ne qualifie pas les
interactions entre plusieurs documents d’un dossier enregistré.

## Essai apparié

Les huit cas et leurs annotations sont définis dans `oracle_cases.json`.
Chaque paire automatique/oracle lit **exactement le même TXT**. Le modèle
automatique est celui épinglé par le chargeur de production. L’oracle
injecte des intervalles UTF-8 typés sans identifiant de propriétaire,
les traite comme propositions modèle à confiance 1 et appelle le vrai
résolveur de propagation et le plan de revue. Il ne fait ni l’inférence,
ni l’arbitrage initial, ni la récupération ultérieure par relecture du
modèle. La vérité d’identité est externe aux deux parcours. Les prénoms
ou patronymes réellement indéterminables dans la fixture n’ont pas
d'identifiant de référence. Deux mentions textuellement identiques
peuvent porter deux identifiants distincts.

- En amont de la résolution, relever les intervalles typés de référence
  présents dans `seed_input` puis dans `seed_output`. Ce sont des candidats
  déjà traités par l’admission, pas les sorties brutes du modèle.
- Statut d’une mention : intervalle et catégorie exacts avec groupe
  proposé ou revue, catégorie incorrecte sur l’intervalle exact,
  frontière incorrecte, ou aucune proposition comparable.
- Paire de mentions de même catégorie : comparer la relation **dans**
  chaque passage, sans aligner les numéros de groupe des deux passages.
  Les paires en attente ou sans mention exacte ne sont pas comparables.
  Deux propriétaires annotés distincts et un même groupe donnent une
  fusion erronée ; l’inverse donne une fragmentation.
- Une mention sans propriétaire annotable est comptée séparément.
  La remplacer ne prouve pas une fusion ni une résolution correcte.
- Un conflit qui survit à l’oracle démontre que rater les limites de
  la mention n’est pas nécessaire pour produire ce conflit. Une
  disparition du conflit ne permet pas à elle seule d’incriminer
  GLiNER : la confiance, les candidats hors périmètre et les étapes
  court-circuitées changent. Rien ici ne mesure la confidentialité d’un
  export réel ni un taux de rappel sur des documents juridiques.

Depuis la racine du dépôt, après avoir compilé le diagnostic et préparé
les [actifs locaux vérifiés](M7-3-LOCAL-DIAGNOSTIC.md) :

```bash
OUT="$(mktemp -d "$HOME/pc-oracle-pairs.XXXXXXXX")"
python3 benchmarks/m7/identity-diagnostic/compare_oracle.py synthetic \
  --binary ./target/release/m73-identity-diagnostic \
  --models "$MODELS" --ort "$ORT" --out "$OUT"
```

Sous Windows natif, utiliser Python 3.11, le binaire `.exe`, la DLL ONNX
locale et un répertoire privé vide sous `LOCALAPPDATA`.

### Rejouer sur son propre document sans partager le texte

Annoter de manière indépendante quelques personnes et leurs graphies,
avec au moins un homonyme ou une forme courte ambiguë. Utiliser
[`GOLD.json` et `ORACLE.json`](M7-3-LOCAL-DIAGNOSTIC.md#préparer-une-petite-expérience-oracle-locale)
sur le TXT original inchangé. Pour le diagnostic oracle, ajouter
`--private-report` afin de conserver les sorties par occurrence localement.
Le fichier de référence peut être ciblé ; dans ce cas, les scores de paires
portent sur les mentions annotées, et les totaux de revue, sur le document
entier. L’idéal est d’annoter toutes les occurrences des identités choisies
et leurs compétiteurs plausibles. L’injection d’un petit sous-ensemble
ne simule pas un détecteur parfait pour l’ensemble du document.

```bash
PAIRES="$(mktemp -d "$HOME/pc-oracle-comparaison.XXXXXXXX")"
python3 benchmarks/m7/identity-diagnostic/compare_oracle.py compare \
  --automatic "$AUTO/identity-private.json" --oracle "$ESSAI/identity-private.json" \
  --gold "$REF/GOLD.json" --out "$PAIRES"
```

Le comparateur refuse les sources différentes, les modes inversés et
les mentions de référence absentes des injections. Il ne relance aucun
moteur. En mode `compare`, seul `oracle-comparison-aggregate.json` est
produit par défaut, sans texte, chemins, positions ni identifiants.
Ajouter `--private-details` pour voir, pour chaque intervalle, les numéros
de groupe des deux passages et l’identité de référence. Ces numéros ne
sont pas comparables d’un passage à l’autre. Ce fichier doit rester local.
Garder les rapports
détaillés, références et annotations dans un dossier privé hors Git.

## Première mesure : Linux x86-64, CPU, vrai modèle épinglé

Le moteur est celui de `d1c55a640027015b20840e253306ca3e1caf434b` (sans
changement Rust dans ce lot), GLiNER ONNX SHA-256
`aaa003afb6e272691c58f8ca2e22d0d19de35d073bf903af9efebf1d340f9256`,
ORT Linux 1.24.3 vérifié. Le SHA-256 de la fixture établie avant mesure
est `100c5f8cc68646649e15ffaaa0f05d3068a875cdf18dc7a5d79200ddf5bda8c0`.
Deux campagnes ont produit le même
[rapport agrégé](../../benchmarks/m7/identity-diagnostic/oracle_baseline.json)
octet pour octet. Ce rapport exclut les mesures de temps.

| Mesure (8 cas, 31 mentions) | Automatique | Oracle |
| --- | ---: | ---: |
| Mentions exactes (avec ou sans revue) | 28/31 | 31/31 |
| Mentions inscrites dans un groupe proposé | 26/31 | 27/31 |
| Décisions obligatoires sur ces cas | 2 | 4 |
| Paires de même propriétaire incorrectement séparées | 2/22 comparables | 5/25 comparables |
| Paires de propriétaires distincts incorrectement fusionnées | 4/9 comparables | 4/9 comparables |

En automatique, 22 des 31 mentions étaient déjà exactes dans
`seed_input` et dans `seed_output`. Les autres mentions exactes au stade
final viennent du traitement en aval. Points discriminants :

- **Prénom seul :** une occurrence absente en automatique devient
  substituable avec l’oracle, mais dans un autre groupe que les trois
  autres mentions de la même personne. Cela rend trois paires
  comparables et révèle trois séparations : pas trois régressions
  attribuables à l’oracle.
- **Patronyme partagé :** deux conflits persistent malgré des intervalles
  exacts et des civilités distinctes. Les deux occurrences ont
  `propagation.multiple_owners` et deux candidats compatibles dans les
  deux modes. Cela démontre la persistance du problème, pas la
  contribution individuelle de chaque filtre à la cause.
- **Formes indéterminables :** le patronyme et le prénom non qualifiés
  sont manqués en automatique et envoyés en revue par l’oracle. Ces deux
  décisions supplémentaires ne sont pas un échec de regroupement.
- **Homonymes exacts :** les quatre mentions sont bien repérées dans
  les deux modes, mais réunies en un seul groupe : les quatre paires
  croisées sont incorrectes dans les deux modes. C’est le cas de sûreté
  à traiter en priorité avant de chercher à réduire le nombre de revues.
- **Typographie :** deux séparations de paires persistent avec les
  intervalles exacts, tandis que le cas de nom composé distinctement
  annoté est correct dans les deux modes. Le petit lot ne justifie pas
  de normaliser ou fusionner toutes les variantes sans preuve.

Le test de bout en bout synthétique du diagnostic et les tests Python
du comparateur passent en local. Les résultats du document privé
restent à mesurer sur le poste, avec les rapports appariés.

## Architecture à évaluer, sans l’implémenter ici

Séparer trois choses actuellement proches : **plausibilité pour
l’occurrence**, **possibilité technique d’appliquer un remplacement** et
**autorisation de décider automatiquement**. Conserver la provenance des
indices par occurrence (et des contre-indices) jusqu’à la revue. Un refus
local doit rester explicable et ne pas redevenir une preuve positive
parce que la graphie est partagée. Une graphie commune peut aider à
chercher, jamais suffire à créer une identité commune.

Comparer d’abord, en observation seule, les candidats trouvés par graphie,
les candidats retenus après contexte local et ceux présentés à la revue.
Puis évaluer un regroupement fondé sur les preuves locales, avec
contraintes d’incompatibilité explicites et abstention quand il reste
plusieurs propriétaires plausibles. Conserver la sûreté de la
réécriture : un effet sur l’identité ne justifie ni de laisser une mention
sensible en clair ni de fusionner deux homonymes. Valider sur des cas
indépendants les fusions, fragmentations et cas non comparables, en plus
du volume de revue et des contrôles de confidentialité et de restauration
existants. Ne fixer aucun seuil à partir de ces huit exemples.

La décision d’architecture et le protocole du lot indépendant figé sont
documentés dans [Résolveur à preuves par occurrence](M7-3-RESOLVER-DESIGN.md).
