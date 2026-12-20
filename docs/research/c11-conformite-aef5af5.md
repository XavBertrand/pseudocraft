# C11 : contre-vérification de la consolidation documentaire

Périmètre audité : `aef5af5a783106c5a48ab6d14c995ba630dc6744` sur
`research/pr57-gliner25-c11-local`, contre la demande de consolidation
documentaire et son audit postérieur. Le résultat précédent n’était pas
une conformité complète. Cette passe vérifie les écarts par chemin de
code et sépare corrections, preuves synthétiques et qualification restante.

| Demande | Écart constaté sur la base auditée | Correction et preuve | Limite restante |
| --- | --- | --- | --- |
| Rôles documentaires, bruit et homonymes | La consolidation distinguait déjà preuve forte et label faible, mais un champ explicitement nommé pouvait être contredit par un raccourci automatique. Certains parenthésages ou rôles de liste échappaient encore au garde. | Abstention locale sur champ explicitement contradictoire, sur certains rôles parenthétiques et sur une liste continuée d'un cadre familial. Les témoins contrastifs conservent les reprises indépendantes et la restauration. | La grammaire est bornée ; elle ne résout pas tous les référents d'une phrase libre. Un label ou une répétition ne justifie jamais à lui seul un titulaire. |
| Niveaux A/B/C et groupage | Le nouveau trajet de suggestions ne proposait qu'un titulaire vérifiable. L'interface pouvait ne pas présenter la carte d'arbitrage dans la voie native associée. Des ensembles de choix répétés ne prouvent pas le même titulaire. | Pour une occurrence compatible avec plusieurs titulaires déjà établis, le plan propose les alternatives, sans présélection ni attribution automatique. La carte expose les choix et leur extrait source ; plus de choix groupé automatique entre plusieurs propriétaires compatibles. Un lien par occurrence est validé par le plan de revue courant, la source et le dictionnaire. Aucun groupe ou partition ne se substitue à un arbitrage non démontré. | Les titulaires non établis ou encore incompatibles restent en revue. Les partitions arbitraires de familles ne sont pas synthétisées sans preuves. |
| Pool, scores et lignes sans projection exacte | Le transport fonctionnel était indépendant du plafond du journal, mais le bilan ne distinguait pas explicitement les relations avec la projection S2 et celles avec les lignes finales NeMo. | Deux recensements géométriques intégralement distincts sur les hypothèses décodées coalescées : concordance, alias de label, alternatives à mêmes bornes, composantes absorbées, recouvrements et absence de recouvrement. Les occurrences du même signal ne deviennent pas des votes. L'absence et la troncature sont distinguées. | Le dénominateur n'est pas le tenseur brut, ni une vérité de sensibilité. Un changement de recouvrement n'est pas une perte évitable démontrée. La ventilation chiffrée du dossier pilote exige son nouveau diagnostic local. |
| Écart entre groupes Rust et actions UI | Le terme « isolée » mélangeait les mentions jamais proposées et celles proposées mais inaccessibles. L'aperçu validé n'a plus de carte éditable. | Le JSON distingue couvertes, proposées indisponibles et jamais proposées ; total unique réconcilié et motifs cumulables séparés. En aperçu validé, la charge de l'éditeur n'est pas annoncée comme mesurée. | Les anciens agrégats ne permettent pas de reconstituer les motifs individuels. Une proposition UI n'est ni une autorisation Rust ni un geste mesuré. |
| Persistance et restauration | Le stockage avait été étendu, mais le redémarrage n'était pas exercé dans un véritable second processus pour les preuves fonctionnelles C11, et le rapprochement du périmètre pouvait être plus strict. Une trace retenue seulement en partie ne devait pas être déclarée complète. | Liaison supplémentaire au texte et au périmètre restauré, tests préparation/validation/export et redémarrage réel du service dans un second processus Linux avec protecteur de test. Corps exact restauré, BOM et CRLF compris ; ancien coffre sans preuve reste inconnu. Témoin natif Windows enrichi avec DPAPI et phase approuvée/réouverte distincte. | Témoin Windows non exécuté dans cette passe. Un dictionnaire courant différent peut légitimement changer les propositions. La trace C11 locale brute n'est pas reconstruite par inférence. |
| Sensibilité des faux positifs | Dates de naissance, âges et durées étaient pour l'essentiel neutres sans sous-qualification ; un second prénom explicitement documenté restait générique. Certaines références datées de correspondance restaient en revue faute de preuve positive. | Signification et politique séparées. La route nominale des prénoms intermédiaires explicitement documentés reste en revue. Préservation des références datées uniquement pour champ documentaire entier, à bornes certaines, sans protection concurrente. Les dates de naissance, âges, durées, courriels valides ou obfusqués et plages mixtes restent protégés. Catégories contrôlées dans l'agrégat, jamais le texte. | Les dates ou rôles en texte libre sans preuve structurée restent indéterminés ; on n'en déduit pas la publication. |
| Benchmark et ablation | Premier tableau : R2/R3 et R4/R5 groupés, et attribution surtout mesurée par paires. L'overlay historique n'était pas livré pour un rejeu exact. | Mesure par occurrence et qualité des options contre des ancres indépendantes, sans modifier le corpus/oracle précédent. Rejeu historique à overlays scellés. R4 isolé ; contre-factuel de l'activation des monomots `person_name` sans civilité. | Le contre-factuel ne sépare pas toutes les interactions R2/R3 ; résultats expérimentaux sur trois récits, pas un effet prospectif ni un résultat sur le dossier pilote. |

## Analyse des contributions

- R4, à paramètres constants et avant le filtrage par groupes, apporte
  7 / 10 lignes de candidats (injection native / finale), sans modifier
  la revue initiale ni les attributions automatiques. Le filtrage R5
  réduit ensuite le nombre de membres éligibles de 70 à 63 dans chacun
  des deux parcours. La borne prudente reste 363 / 366 ; aucun gain de
  gestes n'est revendiqué à partir de cette seule mesure.
- Au sein de R23, retirer uniquement le nouveau trajet des monomots
  `person_name` sans civilité donne 417 / 424 lignes et 27 / 48
  substitutions automatiques ; le réactiver donne 364 / 367 et 80 / 105
  sur le même corpus. C'est l'effet marginal de ce trajet dans la variante
  testée, pas une séparation générale des rôles et des monomots.
- Les témoins de protection sont intentionnellement appariés par dossier
  et point d'injection. Une restauration exacte est constatée pour les
  exports autorisés avec des décisions de test ; cela ne signifie pas que
  l'export se réalise sans revue.

## Reproduction et réserves

```bash
cargo test --locked -p anonym-core --features nemo-c11,nemo-replay,identity-diagnostics \
  --lib --example c11_nominal_witness --test final_export_guard \
  --test pr57_group_confirmation --test s2_automatic_pseudonyms \
  --test repeated_mentions --test iban_malformed_field
cargo test --locked -p anonym-service --features s2-storage --lib
cargo check --locked -p anonym-core --features nemo-live-s2,nemo-replay,identity-diagnostics
python3 benchmarks/synthdoc-c11/run-ablation.py --out /tmp/ablation-c11 --cell R0 --cell R4 --cell R2approx
(cd apps/desktop && npm ci && npm test && npm run build)
```

Le rejeu historique est prévu sur Linux/WSL avec les dépendances Cargo
déjà disponibles. La mesure par occurrence et les nouveaux tests vérifient
la révision candidate ; les archives du rejeu ne prétendent pas reproduire
une révision plus récente que le point historique épinglé.

Le run Windows précédent du bouton d'export concernait un autre commit.
Il a compilé le portable mais n'a pas ouvert de session WebDriver. Il ne
valide donc aucun clic, dialogue natif ni redémarrage sur la révision
candidate. La qualification Windows, DPAPI et le nombre de décisions du
dossier réel restent ouverts. Aucun dossier réel, poids, seuil, requête,
oracle antérieur, VAL ou TEST n'a été changé ni ouvert pour cette passe.

## Résultat de la passe corrective

Sur les trois récits fictifs inchangés, en injection native / finale :

| Mesure | Candidat de cette passe |
| --- | ---: |
| Lignes de revue, inchangées par rapport à la livraison précédente | 364 / 367 |
| Titulaires automatiques corrects parmi 166 occurrences évaluables par injection | 80 / 105 |
| Titulaires automatiques incorrects, ou non vérifiables s'ils sont attribués | 0 / 0 |
| Lignes proposant des choix vérifiés par le plan | 227 / 230 |
| Occurrences connues avec une option correcte | 7 / 10 |
| Occurrences sans titulaire établissable par l'oracle, avec options de revue | 220 / 220 |
| Couverture après export et décision de test | 469/469 par injection |
| Violations d'abstention automatique ; fusion automatique erronée | 0 / 0 dans les six essais |
| Restauration exacte | 6/6 |

Les alternatives ajoutées sont des **choix**, pas des décisions en moins.
Les occurrences sans titulaire de référence ne sont pas créditées comme
liens corrects. Aucun effet sur les décisions du dossier privé ne peut
être déduit de ces chiffres.

Sur le code intégré : 214 tests Rust moteur et intégration ciblée
réussis (1 ignoré historique), 60 tests du service sur Linux réussis
(6 ignorés historiques), 135 tests frontend réussis, build TypeScript/Vite
et cohérence des 38 commandes Tauri vérifiés. Le noyau de la route
`nemo-live-s2` compile sans charger de modèle. Le run Windows précédent
n'a pas atteint l'interface et ne valide pas cette passe.

## Dernier contre-contrôle : prénom court dans un rôle familial

Référence de cette vérification : `8d0f77be7327e2bbabf59b2a7e50c20c2a54174a`.

**Hypothèse réfutée.** Le veto familial protégeait les patronymes seuls,
mais pas un **prénom** isolé. Dans le témoin fictif « Père : Monsieur
Abel Varmont » / « Fils : Abel », le moteur liait aussi le second « Abel »
au père. Le fait de disposer d’un seul prénom connu ne prouve pas que le
titulaire du rôle familial soit cette personne.

- L’occurrence reste en revue si un rôle familial reconnu localement
  n’est pas résolu pour ce prénom. Une occurrence indépendante ne perd
  pas son attribution. La correction ne change pas les preuves
  utilisées par le trajet des patronymes.
- La proposition de groupe porte le veto existant par membre. Un alias
  présent dans le dictionnaire, y compris un alias préparé pour une
  autre occurrence dans le même texte, ne réintroduit pas le lien
  comme candidat de prénom dans ce contexte.
- Le test a échoué avant correction. Après correction, il vérifie
  quatre mises en forme et trois labels neuronaux injectés : les
  occurrences ambiguës ne sont ni attribuées ni regroupables ; les
  occurrences certaines conservent leurs substitutions, l’export
  incomplet reste bloqué et l’export après protection explicite distincte
  permet la restauration octet pour octet.
- Les six résultats du benchmark apparié existant sont identiques à ceux
  de la référence vérifiée, hors mesure du temps. Le test ajouté exerce
  un risque distinct qui n’était pas exposé par ces six résultats.

**Validité des conclusions.** Le bruit de labels et la persistance des
preuves ont été vérifiés avec des entrées injectées ; ce n’est ni une
mesure d’inférence ni une preuve de généralisation. La source des anciens
écarts du pilote n’est pas attribuable occurrence par occurrence à partir
de ses anciens compteurs. Seul un nouveau diagnostic agrégé produit en
local sur une analyse fraîche permet de mesurer les décisions restantes du
dossier réel. L’objectif inférieur à 100 / 50 / 20 et la qualification
Windows WebView2/DPAPI restent non démontrés. Les contrôles du corpus,
seuils, poids, requêtes S2 et oracles historiques n’ont pas été modifiés.
