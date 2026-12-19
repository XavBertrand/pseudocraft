# PR #57 · preuves contextuelles, résultats sans activation

## A2 et A4 : distinguer potentiel et preuve

Les trois groupes contaminés sont des homographes exacts :
ACC‑01 7/7 (49 paires intertitulaires), ACC‑02 8/9 (72), ACC‑03 4/6 (24).
ACC‑01 et ACC‑02 donnent des oppositions de personnes dans certains passages,
mais pas un rattachement univoque de chaque occurrence. ACC‑03 donne seulement
des intitulés de fonction. Une personne peut cumuler ces fonctions : le texte
ne suffit pas à séparer les deux titulaires.

Sur les 402 lignes hors A : 130 préservations annotées ; 89 organisations ;
65 bornes ou types incompatibles ; 45 initiales ; 38 patronymes ; 18 prénoms
seuls ; 6 singletons ; 3 variantes nominales ; 3 répétitions non groupées ;
3 hors référence explicite ; 2 ambiguïtés de titulaire. Catégories exclusives.

Les 182 actions O5 encore évitables après A sont une autre partition :
64 organisations, 44 initiales, 35 à l'intérieur des groupes homographes,
20 patronymes, 18 prénoms seuls, 1 rapprochement entre groupes purs de graphies
différentes. Sur 89 mentions d'organisation, 75 apparaissent dans des
dénominations complètes réitérées, mais aucune ne comporte de forme juridique
explicite ou d'identifiant d'entreprise attesté disponible à l'association.
Ce n'est pas une preuve d'identité organisationnelle. Une dénomination
qui contient « Société » ou « Régie » ne suffit pas à démontrer le statut.

[Audit reproductible A2/A4](https://github.com/XavBertrand/pseudocraft/blob/75f29c226396aae908b327b4a7b8973224cb8fc9/docs/research/pr57-a2-a4-forensics.md).

## A3, A4 et B2 : essais réversibles sur branche de recherche

- **A3** : date de naissance directement attribuée en apposition fermée, ou
  contraste nominatif explicite, peuvent faire retirer le groupe des suggestions,
  pas attribuer automatiquement un titulaire. Une date discordante peut être une
  erreur du texte ; elle appelle arbitrage, pas une partition automatique. Le signal
  borné « l'autre » n'est qu'un drapeau de prudence. Aucun rôle ou changement
  de section ne suffit. Sur ACC, A et A3 ont les mêmes 733 lignes et 42 groupes
  (37 purs, 3 contaminés, 2 non scorés). Aucun groupe pur rejeté, aucun contaminé
  détecté par les nouveaux indices : les motifs de source requis sont absents.
- **A4 organisations** : dénomination complète exacte avec forme juridique explicite
  compatible, sans mélange de raisons sociales, rapprochement par racine ou acronyme.
  Les conflits de formes ou SIREN liés de manière vérifiée sont des vetos.
  Confirmation et restauration testées ; zéro occurrence admissible sur ACC.
- **B2** : revalidation séparée d'une preuve structurelle de rôle documentaire et
  de bornage à partir de la source actuelle et du plan Rust. Elle ne modifie pas
  le garde produit et ne déduit pas la non-sensibilité d'une absence de conflit.
  Sept tests ciblés incluent 19 témoins de même forme. Le garde refuse toujours la
  mise en clair du témoin sensible ; après substitution autorisée, IBAN, préservation
  du montant et restauration sont conformes. Zéro certificat parmi les 79 indices B
  sur ACC avec les critères durcis. Aucune conclusion prospective sur DEV340.

[A vs A3, captures et coût](https://github.com/XavBertrand/pseudocraft/actions/runs/50474005355) ·
[A4 témoins](https://github.com/XavBertrand/pseudocraft/actions/runs/50474175139) ·
[B2 et garde](https://github.com/XavBertrand/pseudocraft/actions/runs/50473958978).

Temps Rust A→A3, après échauffement, médiane de sept inspections sur le même runner :
ACC‑01 15,0→16,9 ms, ACC‑02 27,6→31,7 ms, ACC‑03 13,0→14,7 ms ;
ACC‑04 à 06 chacun <0,2 ms. Il s'agit de l'inspection des propositions, qui
comprend la préparation d'une copie, pas de la latence complète ni de l'inférence.

## Combinaison sur les mêmes captures et le même plan

| Bras | Revues Rust | Groupes proposés | Pur / contaminé / non scoré | Preuves ou indices de préservation | Actions théoriques restantes* |
|---|---:|---:|---:|---:|---:|
| B1, gel | 733 | 0 | 0 / 0 / 0 | 0 | 733 |
| A, gel | 733 | 42 | 37 / 3 / 2 | 0 | 484 |
| B, gel | 733 | 0 | 0 / 0 / 0 | 79 indices | 733 |
| A2+A3+A4 | 733 | 42 | 37 / 3 / 2 | 0 | 484 |
| B2 | 733 | 0 | 0 / 0 / 0 | 0 certificat | 733 |
| A2+A3+A4+B2 | 733 | 42 | 37 / 3 / 2 | 0 certificat | 484 |

\* Après acceptation oracle des 37 groupes purs ; pas de geste mesuré, ni une
acceptation réelle, ni un changement du plan. 3 703 bonnes paires, 145 paires
candidat contradictoires, 2 non scorées, 402 lignes hors proposition et
168 fragments nominaux excédentaires parmi la partition proposée. Tous les
groupes sont seulement plausibles. Aucun nouveau groupe suspect ni pur rejeté
sur les six dossiers, faute d'indices entrant dans les grammaires protégées.
L'activation automatique reste telle qu'en B1, sans nouvelle fusion.
Le comparatif ne publie aucun export et ne permet pas de conclure à l'absence
de fuite après confirmation. Les tests injectés des modules démontrent
séparément les assertions de protection et de restauration.

Rejeu combiné [50474348770](https://github.com/XavBertrand/pseudocraft/actions/runs/50474348770),
[agrégat 17304233201](https://github.com/XavBertrand/pseudocraft/actions/runs/50474348770/artifacts/17304233201),
SHA-256 JSON `0e6953f5c738bd6dda76a8404b1fbbf3917c8256ad58d1cd8a2e5fc94161a786`.
Le coût debug n'est pas une latence de distribution ; voir la mesure release
ciblée. Aucun bénéfice additionnel net justifiant une adoption des nouvelles
règles n'est démontré sur ACC. Ne pas assouplir les conditions pour atteindre
un objectif de charge.

## Décision proposée

Conserver A comme prototype de revue humaine à qualifier : afficher les
contextes en regard, montrer les contradictions et permettre un retrait de
sous-ensemble avant confirmation. Toute approche qui présente le titulaire
comme acquis fait courir un risque distinct de la présence d'un groupe
candidat. Mesurer les gestes — ouverture, comparaison, rejet, séparation,
correction — des deux interfaces sur le [témoin synthétique préparé](https://github.com/XavBertrand/pseudocraft/blob/0c6a07287281c3bcacd07bf2c51ec8c27d815f98/benchmarks/pr57-grouped-ui/witness.py).
L'interface n'est pas branchée sur le prototype dans cette phase ; ni les
gestes natifs ni le temps humain n'ont été mesurés.

Ne pas promouvoir B2 : une syntaxe documentaire explicitée n'est pas un
certificat général de non-sensibilité et le garde conserve son autorité.
Continuer à tester le rôle documentaire sur DEV compatible localement,
sans extrapoler les six ACC et sans déplacer les captures privées dans le cloud.

## Mesure release

[Run ciblé 50474573804](https://github.com/XavBertrand/pseudocraft/actions/runs/50474573804),
[agrégat release](https://github.com/XavBertrand/pseudocraft/actions/runs/50474573804/artifacts/17303549348),
SHA-256 `c47444c37f02cd95a0e4d8787d994c0d9520bad88d87677a8a6078a78410d023`.
Tous les compteurs hors chronométrage sont identiques au rejeu debug.
Médianes de sept inspections après un échauffement, ms :

| Doc | A2+A3+A4 | B2 | Combinaison |
|---|---:|---:|---:|
| ACC‑01 | 18,027 | 0,701 | 18,808 |
| ACC‑02 | 31,344 | 0,726 | 32,196 |
| ACC‑03 | 15,511 | 0,571 | 16,130 |
| ACC‑04 | 0,175 | 0,001 | 0,178 |
| ACC‑05 | 0,245 | 0,001 | 0,244 |
| ACC‑06 | 0,235 | 0,001 | 0,233 |

Temps mur Rust du banc de propositions seul, sur un runner Linux, sans
inférence ni préparation initiale, export ou UI. Le bras B1 n'exécute pas
d'inspection additionnelle. A inclut des préparations de clones nécessaires
au prototype. Ne pas soustraire la mesure A3 d'un autre runner comme un
surcoût isolé d'A4. Le coût d'une preuve B2 réellement acceptée n'a pas été
observé, puisque le compteur est zéro sur ce panel.
