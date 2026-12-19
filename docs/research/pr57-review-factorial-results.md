# PR #57 · comparaison de recherche B1 / A / B / A+B

[Rejeu](https://github.com/XavBertrand/pseudocraft/actions/runs/50472464241)
et [agrégat](https://github.com/XavBertrand/pseudocraft/actions/runs/50472464241/artifacts/17303482940).
SHA-256 JSON : `3411bdd8e9f32a13286563924cb8411967fe0f4e868eca3942ddd5ecaee52ae6`.
Compilation et génération sans accès aux annotations, score externe après
publication du plan local. Seules les six captures synthétiques publiques ACC
V2 sont utilisées ; aucune inférence, aucun modèle, aucun accès VAL/TEST.

Pins : B1 `0ffd0511464133e0e5d624ef0c43ecaac0d62c23` ;
A `31bee2d209cce34dd4d228e4c9a1f1871e316e8d` ;
B `34b0deab52ef337f3eab90e48374e0b298137872`.
Banc `af314c70641fdfc0970a9b4baa638ed887e3d96d`.
Le plan Rust reste B1 dans les quatre bras. Ni A ni B ne relâche un contrôle
d'export ; leur interaction est mesurée sur les propositions.

| Bras | Revues Rust | Groupes proposés | Groupes purs / contaminés / non scorés | Aides préservation | Actions théoriques restantes* |
|---|---:|---:|---:|---:|---:|
| B1 | 733 | 0 | 0 / 0 / 0 | 0 | 733 |
| A | 733 | 42 | 37 / 3 / 2 | 0 | 484 |
| B | 733 | 0 | 0 / 0 / 0 | 79 | 733 |
| A+B | 733 | 42 | 37 / 3 / 2 | 79 | 484 |

\* Correction oracle a posteriori : confirmation hypothétique des groupes
entièrement corrects seulement. Il s'agit d'une estimation d'actions de décision,
non d'une mesure de clics ou de temps ni d'une réduction des lignes Rust.
Les 37 groupes purs portent 286 mentions ; 249 confirmations individuelles
seraient évitées, soit 34,0 % de B1 et 57,8 % des 431 économies théoriques O5.
Les groupes contaminés et non scorés n'obtiennent aucun crédit. Les 3 groupes
contaminés comprennent trois homographies exactes (deux titulaires distincts).
Les 42 groupes portent 331 mentions ; 402 lignes sont hors propositions A.
Le partitionnement proposé fragmente moins les chaînes connues (168 excédents
de fragments contre 452 en ligne par ligne), sans constituer des identités
effectivement acceptées. Son score en paires ne remplace jamais le score groupe :
3 703 paires compatibles, 145 paires contradictoires, 2 non scorées.

| Dossier | Revues B1/A/B/A+B | Groupes purs / contaminés / non scorés | Aides B / préservables | Actions restantes A/A+B* |
|---|---:|---:|---:|---:|
| ACC-01 | 208 | 12 / 1 / 0 | 25 / 47 | 164 |
| ACC-02 | 360 | 15 / 1 / 0 | 27 / 53 | 193 |
| ACC-03 | 147 | 8 / 1 / 2 | 27 / 28 | 111 |
| ACC-04 | 5 | 0 / 0 / 0 | 0 / 0 | 5 |
| ACC-05 | 7 | 1 / 0 / 0 | 0 / 1 | 6 |
| ACC-06 | 6 | 1 / 0 / 0 | 0 / 1 | 5 |

A et B n'ont aucune plage de proposition commune dans ce rejeu ; aucun effet
additionnel de B sur le compteur d'actions ni sur les décisions Rust.
Les 79 propositions B sont confirmées préservables a posteriori, toutes des
références procédurales. Elles couvrent 60,8 % des 130 préservations B1. Le panel
ne contient pas de vrai compte sensible reconnu sous cette étiquette : zéro
fausse proposition observée ne généralise pas. Les 3 codes département parmi
les 82 `sensitive_account_id` ne sont pas ciblés. `state` et `postcode` restent
inchangés.

## Vérification de l'application et rester prudent

- [A : 14 tests d'injection et 3 IBAN](https://github.com/XavBertrand/pseudocraft/actions/runs/50472290837).
  Confirmation unique d'un sous-ensemble explicite, autres membres toujours
  obligatoires. Plan/revue périmés et choix invalides refusés. Application
  atomique, restauration exacte. Une graphie identique n'est pas une preuve.
- [B : 4 tests et rejeu](https://github.com/XavBertrand/pseudocraft/actions/runs/50472458284).
  Le garde B1 refuse `Keep` dans le contre-exemple et ne publie rien ; avec
  substitution autorisée, la protection IBAN et la préservation du montant
  sont exactes et le document se restaure à l'octet près.
- Les quatre bras ACC n'appliquent pas artificiellement les propositions ni le Gold
  et ne publient aucun nouvel export. Ils n'établissent ni effets de bout en bout
  des confirmations ACC, ni restauration post-confirmation ACC, ni gestes WebView2.
  Les preuves d'application restent celles des témoins Rust ci-dessus.
- R8 indépendant : [rejeu explicite neutre](https://github.com/XavBertrand/pseudocraft/actions/runs/50471671971),
  0 flag de neutralisation directe sur les plans ACC, aucune mesure de lisibilité.

Priorité : rendre visible le contexte de chaque membre, séparer les homographes
avant confirmation, et mesurer en aveugle les gestes réels sur des documents plus
longs. Pour B, ne pas introduire d'exception pour atteindre un objectif de charge ;
qualifier séparément la preuve documentaire sur des contre-exemples réellement
sensibles de même forme. Pas d'activation, de push PR #57, de merge ni de
relance des campagnes complètes.
