# Core V2.1 : suivre l'admission métier

Le point zéro est le socle qualifié : 555 correspondances exactes sur 692,
530 mentions critiques intégralement couvertes sur 545, 373 invariants
intersectés et 1 032 lignes en revue. La comparaison historique appariée
compte 766 lignes en revue pour les mêmes six dossiers.

La loss reste figée :
`20 × FN exacts + 4 × FP exacts + 8 × invariants intersectés + lignes en revue`.
Le socle vaut 8 664 et S2 historique 5 438. La loss mesure les candidats
avant revue, pas la confidentialité d'un export. Tout recul de couverture
critique par occurrence bloque une évolution, même si sa loss diminue.
Les contributions des protections indépendantes doivent être vérifiées à
part ; le petit nombre de regex natives NeMo capturées ne constitue pas un
inventaire complet de ces protections.

## Reproduire et lire

```bash
python3 -B benchmarks/core-v2/run.py
cargo run --release --offline --locked --manifest-path tools/engine-v2-bench/Cargo.toml -- \
  compare target/core-v2/corpus target/core-v2/s2-acceptance-v2.json \
  > target/core-v2/benchmark.json
```

Le premier appel utilise la capture figée et génère le corpus reproductible.
L'appel direct affiche le tableau dans le terminal (stderr), tout en gardant
le rapport JSON sur stdout. `convergence` contient le total et chacun des six
dossiers, les composantes de loss, les lignes de revue, la densité pour 1 000
mots et les écarts par rapport au socle et à S2. Un pourcentage négatif
correspond à une augmentation de charge. Les dénominateurs viennent du
manifeste du corpus ; une référence à zéro ou indisponible donne `null`.

Les catégories multiples ont un compartiment dédié : une ligne n'est pas
comptée plusieurs fois. Le motif, la catégorie et le nombre de véritables
décisions ou de gestes restent `null` lorsqu'aucune action humaine distincte
n'est modélisée ou constatée. Une ligne en revue ne prouve ni un clic, ni un
arbitrage humain distinct.

Les preuves natives (y compris les alternatives non retenues) sont accessibles
via le registre fourni au moteur. Elles ne suffisent pas à créer un candidat.
Le benchmark lit maintenant les catégories et le statut effectifs fournis par
Core V2 ; l'oracle intervient seulement après l'analyse. Le rapport liste les
éventuelles pertes d'octets couverts par occurrence critique, en référence au
socle. Ces données et positions ne concernent que les six dossiers fictifs.

| Étape | Loss | Lignes en revue | Couverture critique |
|---|---:|---:|---:|
| Socle figé | 8 664 | 1 032 | 530/545 |
| Historique S2 apparié | 5 438 | 766 | 530/545 |
| Préparation V2.1 (sans changement de politique) | 8 664 | 1 032 | 530/545 |

La préparation ne compte pas comme un essai d'optimisation : elle ne change
aucune admission ni proposition de protection. Les essais suivants se limitent
à cinq mécanismes significatifs, avec résultats conservés même en cas de rejet.

## Essai 1 / 5 : cotes de pièces dans un titre explicite

Une ligne autonome `Pièce AB-123` apporte une preuve de contexte positive
qu'un bref code de série est une cote de pièce et non un identifiant de compte.
Le moteur conserve uniquement les candidats de type compte dans cette géométrie
stricte, sans preuve indépendante concurrente et sans chevauchement avec un
autre candidat. « Repère », une « pièce d'identité », une ligne de prose, et
les autres formats ou preuves restent soumis au comportement inchangé.

| État | FN exacts | FP exacts | Invariants intersectés | Lignes en revue | Loss |
|---|---:|---:|---:|---:|---:|
| Préparation | 137 | 477 | 373 | 1 032 | 8 664 |
| Essai 1 | 137 | 455 | 351 | 1 010 | 8 378 |

Retenu sur les six dossiers : les 22 cotes correspondent toutes à un invariant
annoté ; aucune intersection avec une mention sensible, une protection
automatique historique capturée ou une perte de couverture critique par
occurrence. La couverture pleine reste 530/545. Les 22 lignes évitées sont
réparties 2 / 11 / 9 / 0 / 0 / 0 (ACC-01 à ACC-06) : 54,5 lignes pour 1 000
mots, soit 2,1 % de moins que le socle, mais 31,9 % de plus que S2 historique.
Ce ne sont pas 22 décisions utilisateur observées. La comparaison porte sur
des candidats, non une nouvelle preuve de non-fuite après export.

### Consigner un essai rejeté

Pour comparer aussi la couverture au dernier essai accepté, conserver son JSON
du même corpus et ajouter `--previous chemin/essai-accepte.json` à la commande
`compare` directe. Le garde vérifie les empreintes des entrées, les six dossiers,
le verdict sécurité précédent et les bornes UTF-8. Il déclare séparément les
pertes par rapport au socle et par rapport au précédent. L'absence de rapport
précédent est explicitement indiquée, pas assimilée à une comparaison réussie.

Un refus de sécurité renvoie toujours une erreur et un code de sortie non nul,
mais la commande directe produit le rapport et le tableau complets, y compris
les autres dossiers. Les métriques d'un refus ne sont pas un gain retenu.
Les faux négatifs sont ventilés par catégorie exacte erronée, bornes erronées
avec ou sans catégorie correcte, et absence de recouvrement en sortie, avec
ou sans observation amont enregistrée. Ce dernier comptage n'établit pas à lui
seul qu'un candidat était au-dessus du seuil ou exploitable.

## Essai 2 / 5 : code de département explicitement désigné

Un code court introduit immédiatement par « département » n'est pas assimilé à
un code postal. Le motif reste borné aux candidats géographiques, sur la même
ligne, sans preuve concurrente. Un code postal complet, un numéro sans contexte,
une plage suivie du reste d'un mot/code et les formats non reconnus restent en
revue. Le moteur ne valide pas une nomenclature administrative.

| État | FN exacts | FP exacts | Invariants intersectés | Lignes en revue | Loss |
|---|---:|---:|---:|---:|---:|
| Après l'essai 1 | 137 | 455 | 351 | 1 010 | 8 378 |
| Essai 2 | 137 | 431 | 327 | 986 | 8 066 |

Retenu : les 24 codes supplémentaires correspondent à un invariant annoté
(1 / 22 / 0 / 0 / 1 / 0). Aucune perte de couverture critique par rapport au
socle ni à l'essai 1, aucun chevauchement avec une annotation sensible ou une
protection automatique historique capturée. Couverture critique : 530/545.
Reste 986 lignes (53,2 / 1 000 mots, −4,5 % vs socle, +28,7 % vs historique).

## Essai 3 / 5 : initiale adjacente à un patronyme déjà admis

Le moteur étend la plage non résolue d'un patronyme neural à son initiale
adjacente, sans inventer un candidat ni rattacher une identité. La graphie et
l'espace du texte restent intacts ; une civilité, une autre plage candidate ou
une preuve indépendante empêche l'extension. Le premier prénom complet, les
initiales éloignées et les variantes ne sont pas propagés.

| État | FN exacts | FP exacts | Invariants intersectés | Lignes en revue | Loss | Critiques couvertes |
|---|---:|---:|---:|---:|---:|---:|
| Après l'essai 2 | 137 | 431 | 327 | 986 | 8 066 | 530/545 |
| Essai 3 | 136 | 430 | 327 | 986 | 8 042 | 531/545 |

Retenu pour la couverture, pas pour l'ergonomie : une extension observée
(ACC-02) recouvre exactement une mention critique sans couvrir d'invariant
supplémentaire, sans perte d'octets au socle ou à l'essai 2 et sans changement
du nombre de lignes. Aucun lien d'identité proposé ni appliqué.

## Essai 4 / 5 : folios pris pour des dates

Un index entier du type « folio 04/12 », identifié par son libellé et de forme
numéro/total cohérente, est préservé. Une date complète ou découpée, un simple
« 04/12 », un ratio incohérent, une autre preuve ou un chevauchement restent
inchangés. Cette règle n'établit aucune politique générale de préservation
des dates.

| État | FN exacts | FP exacts | Invariants intersectés | Lignes en revue | Loss | Critiques couvertes |
|---|---:|---:|---:|---:|---:|---:|
| Après l'essai 3 | 136 | 430 | 327 | 986 | 8 042 | 531/545 |
| Essai 4 | 136 | 379 | 276 | 935 | 7 379 | 531/545 |

Retenu : les 51 folios sont des invariants annotés (18 / 11 / 13 / 3 / 3 / 3).
Aucune perte de couverture critique par rapport au socle ni à l'essai 3, aucun
chevauchement avec une annotation sensible ou une protection automatique
historique capturée. Reste 935 lignes (50,5 / 1 000 mots, −9,4 % vs socle,
+22,1 % vs historique).

## Essai 5 / 5 : rendre explicite l'obligation de protéger un courriel reconnu

Une regex de courriel NeMo indépendante, publiée avec des bornes exactement
identiques et la catégorie inchangée, rend la mention `Protect`. Une preuve
neuronale seule, une observation réconciliée hors sortie ou un simple
chevauchement ne suffit pas. L'obligation ne disparaît pas de la revue et
n'autorise ni remplacement automatique, ni allocation de pseudonyme, ni export.
Cela ne remplace pas les protections déterministes historiques.

Retenu pour rendre le contrat de protection explicite, sans gain de loss :
les 12 courriels concernés restent dans les 935 lignes, désormais avec le motif
« protection obligatoire ». FN 136, FP 379, invariants 276, loss 7 379,
couverture critique 531/545. Aucune perte critique vs socle ou essai 4.
Les deux observations regex de carte écartées à la réconciliation ne sont pas
réadmises par cette règle ; leur traitement reste à qualifier séparément.

## Bilan du jalon

Sur les six dossiers, sans nouvelle inférence et avant revue : loss
**8 664 → 7 379 (−14,8 %)**, 556/692 correspondances exactes (+1),
précision **59,47 %** (+5,69 points) et rappel **80,35 %** (+0,14 point).
La couverture géométrique intégrale des mentions critiques passe de 530 à
531 sur 545. Aucune perte critique contrôlée à chaque essai ni recul parmi
les protections automatiques historiques capturées. **935 lignes restent en
revue** contre 1 032 au socle et 766 chez S2 historique. Rien ne permet encore
de convertir ce comptage en décisions distinctes, gestes, ou durée de revue.

Les 136 faux négatifs exacts se ventilent en 38 erreurs de catégorie à bornes
exactes, 56 de bornes avec la bonne catégorie, 9 mêlant bornes et catégorie,
20 sans recouvrement en sortie mais avec une observation amont enregistrée,
et 13 sans recouvrement observé dans les entrées capturées. La dernière
catégorie ne prouve pas une absence dans des tenseurs non archivés. Le résidu
dominant de revue est nominatif (494 lignes Personne) ; il ne justifie pas
une suppression de règles ni une attribution d'identité.

Les références d'identité du corpus sont maintenant dénombrées séparément
pour les personnes et les organisations, à l'intérieur d'un même dossier.
Les alternatives humaines ambiguës sont exclues des paires certaines. Ce
n'est pas une résolution ni un score de regroupement.

Coût local du binaire chaud, sept rejeux des six dossiers : médiane 33,4 ms
pour le rapport complet (27,8–46,8 ms), dont 4,6 ms cumulés pour l'analyse du
moteur. Mesures indicatives, hors compilation et construction du corpus.
Les 15 tests Rust, Rustfmt et Clippy strict passent ; deux relectures complètes
sous blocage réseau donnent le même rapport hors temps. Le test négatif
d'instrumentation vérifie qu'un recul par rapport à une référence précédente
fait échouer le processus tout en produisant les six diagnostics.

Aucun scénario réel, export, restauration, règle ou seuil de production
modifié. Les tests historiques et le contrôle strict restent hors de ce
benchmark rapide. Le budget des cinq essais est consommé.

## Cycle Astra — essai 6 / 10 : classer une référence métier par le contexte

Les titres de pièces explicites alimentent un registre documentaire, constitué
avant toute décision et indépendamment des sorties neuronales. « Repère »,
« cote » ou « pièce » ne suffisent pas seuls : la plage proposée doit être un
code exactement défini par un titre de pièce dans ce dossier. Le contexte
« compte », une graphie inconnue, une preuve indépendante concurrente ou un
chevauchement ne changent pas de comportement.

**Retenu** : loss 7 379 → 6 586, revues 935 → 874, FN 136 inchangés et
critique 531/545. Les 61 préservations supplémentaires (24 / 18 / 19 / 0 / 0 / 0)
sont toutes des invariants annotés ; zéro perte d'octets critiques vs essai 5
et socle, zéro chevauchement avec du sensible annoté ou une protection
automatique historique capturée. Aucun changement de bornage ni de catégorie.

### Essai 7 / 10 : concurrence de bornes sur un destinataire inversé

Une proposition plus large entre en concurrence avec la plage du seul prénom
quand deux composants contigus et une formule positive de destinataire
corroborent une forme inversée. On conserve les observations originales, la
lecture concurrente du composant précédent et l'obligation de revue. Pas de
changement de catégorie, de rattachement, ni d'extension si une troisième
plage ou une preuve indépendante entre en conflit.

**Retenu** : une géométrie critique supplémentaire exacte dans ACC-02,
loss 6 586 → 6 562, revues 874 inchangées (deux lignes en motif
« concurrence de bornes »), couverture critique 532/545. Zéro recul par
rapport à l'essai 6, au premier cycle et au socle.

### Essai 8 / 10 : arbitrer la catégorie d'une carte à bornes fixes

Un candidat « numéro de carte » prend la catégorie métier « carte de paiement »
si une règle indépendante versionnée l'a reconnu à bornes identiques et que
les chiffres satisfont le contrôle de Luhn. Une alternative de règle écartée
ne crée pas une mention ; elle ne fait que corroborer cette catégorie.
Aucune comparaison de scores, aucun changement de bornes ni de sensibilité.

**Retenu** : deux erreurs exactes de catégorie corrigées (ACC-01, ACC-05),
FN 135 → 133, FP 317 → 315, loss 6 562 → 6 514, 874 lignes inchangées.
Couverture critique géométrique 532/545, aucune perte vs essai 7 ou socle.

### Essai 9 / 10 : valider une forme nominative introduite par une civilité

Une civilité à l'intérieur d'une mention Personne est traitée comme un indice
documentaire, pas comme une partie du nom. Le reste de la plage doit présenter
une syntaxe nominative cohérente. Les rôles génériques et les clauses ne sont
pas acceptés comme noms ; lorsqu'un autre candidat ou une preuve indépendante
touche le préfixe, aucune réduction n'est faite. Les observations et la
sensibilité sont inchangées ; aucune identité n'est déduite.

**Retenu** : 21 mentions deviennent exactement bornées, FN 133 → 112,
FP 315 → 294, loss 6 514 → 6 010. Les 874 lignes restent en revue et aucun
octet critique précédemment couvert n'est perdu (532/545). La différence
est un gain de justesse, pas de nombre d'actions.

### Essai 10 / 10 : récupérer une observation amont corroborée

Un indice nominal archivé peut rejoindre la revue uniquement si un contexte
textuel indépendant le corrobore : titre civil syntaxiquement validé, ou
formule explicite de signature suivie d'une forme nominative complète. Aucun
seuil n'est réévalué. Un score élevé sans cet indice indépendant ne suffit
pas ; un chevauchement avec un candidat existant, une règle indépendante ou
une proposition de récupération concurrente empêche l'ajout.

**Retenu** : une mention critique d'ACC-01 retrouvée exactement grâce à une
formule de signature ; le score enregistré de son observation était 0,1166,
mais n'a participé à aucune admission. FN 112 → 111, FP 294 inchangés, loss
6 010 → 5 991, lignes 874 → 875. Il s'agit d'une revue utile de plus,
sans identité attribuée, sans protection retirée et sans décision simulée.
Couverture 533/545, aucune perte contre l'essai 9, le premier cycle ou le socle.

## Convergence cumulée : deux cycles, dix essais

| Étape | Loss | Lignes en revue | Critiques intégralement couvertes |
|---|---:|---:|---:|
| Socle Core V2 | 8 664 | 1 032 | 530/545 |
| 1 — titres de pièces | 8 378 | 1 010 | 530/545 |
| 2 — codes de département | 8 066 | 986 | 530/545 |
| 3 — initiale contiguë | 8 042 | 986 | 531/545 |
| 4 — folios | 7 379 | 935 | 531/545 |
| 5 — obligation courriel | 7 379 | 935 | 531/545 |
| 6 — références de pièces corroborées | 6 586 | 874 | 531/545 |
| 7 — bornage du destinataire inversé | 6 562 | 874 | 532/545 |
| 8 — catégorie carte corroborée | 6 514 | 874 | 532/545 |
| 9 — forme nominative avec civilité | 6 010 | 874 | 532/545 |
| 10 — proposition amont corroborée | 5 991 | 875 | 533/545 |
| S2 historique apparié | 5 438 | 766 | 530/545 |

Les cinq essais du deuxième cycle ont été mesurés et retenus. Le cycle 2
réduit la loss de 18,8 % supplémentaires et les lignes en revue de 6,4 %
par rapport au cycle 1. Par rapport au socle : −30,8 % de loss et −15,2 %
de lignes. S2 historique n'est **pas dépassé** sur ces deux objectifs :
Core V2 est encore à +10,2 % de loss et +14,2 % de lignes. En revanche,
il couvre intégralement trois mentions critiques supplémentaires, et le
rappel exact passe à 83,96 % (581/692, précision 66,40 %).

| Dossier | Loss finale | Lignes (socle → fin) | Lignes / 1 000 mots |
|---|---:|---:|---:|
| ACC-01 | 1 539 | 299 → 255 | 42,7 |
| ACC-02 | 2 538 | 472 → 410 | 61,1 |
| ACC-03 | 1 843 | 228 → 187 | 36,2 |
| ACC-04 | 30 | 9 → 6 | 27,5 |
| ACC-05 | 21 | 13 → 9 | 39,0 |
| ACC-06 | 20 | 11 → 8 | 35,4 |
| Total | 5 991 | 1 032 → 875 | 47,2 |

Les 111 faux négatifs exacts restants : 36 erreurs de catégorie à
bornes justes, 34 erreurs de bornes à catégorie juste, 9 combinant les
deux, 19 sans recouvrement en sortie avec une observation amont, 13 sans
recouvrement dans les entrées archivées. Les 495 lignes Personne restent
le principal facteur de revue ; 861 lignes relèvent de l'admission,
2 de la concurrence géométrique et 12 d'une obligation de protection.
Les gestes et les décisions utilisateur distinctes ne sont pas mesurés.

Vingt tests Rust (15 moteur et 5 bencheur), Rustfmt et Clippy strict passent.
Deux rejeux reconstruits à neuf sous blocage réseau ont produit le même
rapport hors temps. Binaire chaud, sept répétitions : médiane 21,0 ms
(17,9–33,8 ms) pour les six dossiers, dont 4,0 ms cumulés dans le moteur.
Pas de nouvelle inférence, pas de test sur documents réels, pas de preuve
après export, ni de conclusion hors de ces six captures. Aucun onzième essai.

## Troisième cycle : essais 11–15

Référence d’entrée : [essai 10, `8e27610`](https://github.com/XavBertrand/pseudocraft/tree/8e27610abe866ac4bb7186e87c69743e13202dc1).
Les six dossiers, le corpus, les attentes, la capture, les seuils et la formule restent inchangés.
Aucune inférence, liaison à l’application, donnée privée, résolution d’identité ou substitution.

| Essai | FN | FP | Invariants touchés | Lignes | Loss | Précision exacte | Rappel exact | Critiques couvertes |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| Socle Core V2 | 137 | 477 | 373 | 1 032 | 8 664 | 53,78 % | 80,20 % | 530/545 |
| S2 historique | 137 | 223 | 130 | 766 | 5 438 | 71,34 % | 80,20 % | 530/545 |
| 1 | 137 | 455 | 351 | 1010 | 8378 | 54,95 % | 80,20 % | 530/545 |
| 2 | 137 | 431 | 327 | 986 | 8066 | 56,29 % | 80,20 % | 530/545 |
| 3 | 136 | 430 | 327 | 986 | 8042 | 56,39 % | 80,35 % | 531/545 |
| 4 | 136 | 379 | 276 | 935 | 7379 | 59,47 % | 80,35 % | 531/545 |
| 5 | 136 | 379 | 276 | 935 | 7379 | 59,47 % | 80,35 % | 531/545 |
| 6 | 136 | 318 | 215 | 874 | 6586 | 63,62 % | 80,35 % | 531/545 |
| 7 | 135 | 317 | 215 | 874 | 6562 | 63,73 % | 80,49 % | 532/545 |
| 8 | 133 | 315 | 215 | 874 | 6514 | 63,96 % | 80,78 % | 532/545 |
| 9 | 112 | 294 | 215 | 874 | 6010 | 66,36 % | 83,82 % | 532/545 |
| 10 | 111 | 294 | 215 | 875 | 5991 | 66,40 % | 83,96 % | 533/545 |
| 11 | 111 | 204 | 125 | 785 | 4821 | 74,01 % | 83,96 % | 533/545 |
| 12 | 101 | 199 | 125 | 790 | 4606 | 74,81 % | 85,40 % | 533/545 |
| 13 | 89 | 187 | 125 | 790 | 4318 | 76,33 % | 87,14 % | 533/545 |
| 14 | 82 | 180 | 125 | 790 | 4150 | 77,22 % | 88,15 % | 533/545 |
| 15 | 68 | 182 | 125 | 806 | 3894 | 77,42 % | 90,17 % | 543/545 |

### Décisions et effets par mécanisme

| Essai | Verdict et preuve | Lignes ACC-01 / 02 / 03 / 04 / 05 / 06 |
|---|---|---:|
| 11 | Retenu. **−1 170** points, **−90** lignes : 68 dates et 22 montants avec un rôle documentaire positif. Rôles d’acte, de procédure ou d’allocation à un poste/lot. Une date ou un montant sans rôle clair reste en revue. Les salaires, indemnités individuelles, comptes, naissances et dates médicales restent prudents. | 243 / 388 / 132 / 6 / 8 / 8 |
| 12 | Retenu. **−215** points, **+5** lignes, dix correspondances exactes gagnées. Cinq lectures binaires acceptées : les alternatives sont disjointes, le séparateur explique la transition de rôle et aucun troisième conflit ni règle indépendante n’est traversé. Les autres fusions demeurent en revue. | 245 / 391 / 132 / 6 / 8 / 8 |
| 13 | Retenu. **−288** points, douze catégories corrigées sans changer les bornes ni ajouter de ligne. Une alternative du modèle ne fait que proposer la catégorie ; rôle syntaxique local, ou attestation indépendante et argument local, en autorisent le choix. Les usages homographes restent séparés. | 245 / 391 / 132 / 6 / 8 / 8 |
| 14 | Retenu. **−168** points, sept correspondances exactes gagnées, pas de revue supplémentaire. Choix d’une dénomination d’organisation attestée dans son rôle documentaire ; extension seulement si la lecture est unique, réduction seulement pour un introducteur avéré. Ni suffixe partagé, ni raison sociale imbriquée ne suffisent. | 245 / 391 / 132 / 6 / 8 / 8 |
| 15 | Retenu. **−256** points, **+16** lignes : quatorze correspondances exactes et dix couvertures critiques supplémentaires. Les seize propositions restent en revue ; deux ne sont pas exactes au regard de l’oracle. Les indices amont ne sont jamais une autorité : forme et rôle locaux, ou ancre documentaire déjà attestée et syntaxe cible compatible, sont requis. | 250 / 394 / 140 / 6 / 8 / 8 |

Les cinq mécanismes ont amélioré la loss en séquence et sont retenus ; aucun essai significatif rejeté dans ce cycle.
Le critère d’arrêt anticipé (deux gains consécutifs de moins de 1 % sans bénéfice critique ou ergonomique, sans piste générique restante) n’est pas déclenché. Arrêt à 15 selon le budget du cycle ; **pas de conclusion de plateau**.

### Sécurité et limites

- **543/545** critiques couvrent chaque octet de la plage de référence en sortie de candidats. Comparaisons au socle, au dernier état accepté et directement à l’essai 10 : zéro octet critique perdu par occurrence. Les 14 plages regex indépendantes capturées conservent leurs octets couverts ; les douze mandats courriel sont identiques. Aucune préservation ne touche une mention sensible annotée ou un masque automatique historique de la capture. Ce n’est ni une qualification d’export, ni une preuve exhaustive des règles du produit.
- Sur les douze omissions critiques de l’essai 10, dix sont entièrement couvertes. Les deux restantes sont des formes courtes nominatives en tête de sujets coordonnés, dans ACC-03. Les deux plages sont disponibles exactement en amont (trois propositions pour l’une, une pour l’autre). Le contexte de coordination ne justifie pas encore leur récupération ; aucune exception ne les force.
- Les **68 FN exacts** résiduels se répartissent en 24 erreurs de catégorie à bornes exactes, 20 erreurs de bornes à catégorie compatible, 6 mixtes, 10 sans plage retenue mais avec une observation amont, et 8 sans observation recouvrante enregistrée. Ce dernier nombre ne décrit pas le tenseur neuronal original.
- Les 125 invariants encore touchés sont en revue ou protection proposée. Les 806 lignes, soit **43,5 pour 1 000 mots**, sont 40 au-dessus de S2 historique et 226 au-dessous du socle. Les décisions utilisateur réelles et les gestes restent non mesurés.

### Organisation et coût

Un index de preuves immuable distingue attestations documentaires, géométries natives/brutes et plages indépendantes. Les lectures proposent des bornes et des catégories sans statuer sur la sensibilité ; le dernier étage statue sur les obligations et préservations. Les arbitrages gardent l’incumbent en cas d’alternatives multiples ou d’empreintes conflictuelles. Les preuves textuelles ont des bornes UTF-8 ; la source initiale reste accessible, le registre natif est reprojeté sur les plages finales et le rejeu expose raisons, plages originales et indices bruts de récupération.

Tri/indexation des lectures O(N log N), interrogation par début de plage et voisinage local, concurrence binaire bornée à 24 lectures par plage. Les recherches ancrées examinent jusqu’à dix mots par départ, sans inférence ni extension transitive. Les vérifications d’empreintes concurrentes conservent des parcours quadratiques au pire selon le nombre de candidats ; aucun engagement de latence sur un dossier arbitraire.

Rejeu Linux hors ligne, sept répétitions à chaud du même exécutable pour les six dossiers : **50.2 ms** de médiane au total (41.8–63.5 ms), **25.7 ms** cumulés dans le moteur. Compilation non incluse. Résultats identiques hors chronométrage. Rustfmt, Clippy strict et 26 tests Rust passent localement.

Pour V2.2, conserver les propositions et leurs sources pour étudier les rapprochements et mesurer les décisions ou gestes réellement nécessaires. Un nouveau cycle V2.1 éventuel devrait d’abord examiner le potentiel générique des sujets coordonnés et des catégories ambiguës, sans présupposer l’identité ni ouvrir l’export. La décision appartient au prochain jalon ; rien n’est engagé ici.

## Quatrième cycle : essais 16–20

Entrée figée : [`794d6cc`](https://github.com/XavBertrand/pseudocraft/tree/794d6cc657078c6dc2bd62c70fc49bc7c33a6372). Même capture, mêmes six dossiers, mêmes seuils, annotations, protections indépendantes et loss. Code isolé ; aucune inférence, liaison produit, donnée réelle ni résolution d’identité.

| Essai | FN | FP | Invariants touchés | Lignes | Loss | Précision exacte | Rappel exact | Critiques couvertes |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| Socle Core V2 | 137 | 477 | 373 | 1 032 | 8 664 | 53,78 % | 80,20 % | 530/545 |
| S2 historique | 137 | 223 | 130 | 766 | 5 438 | 71,34 % | 80,20 % | 530/545 |
| 1 | 137 | 455 | 351 | 1010 | 8378 | 54,95 % | 80,20 % | 530/545 |
| 2 | 137 | 431 | 327 | 986 | 8066 | 56,29 % | 80,20 % | 530/545 |
| 3 | 136 | 430 | 327 | 986 | 8042 | 56,39 % | 80,35 % | 531/545 |
| 4 | 136 | 379 | 276 | 935 | 7379 | 59,47 % | 80,35 % | 531/545 |
| 5 | 136 | 379 | 276 | 935 | 7379 | 59,47 % | 80,35 % | 531/545 |
| 6 | 136 | 318 | 215 | 874 | 6586 | 63,62 % | 80,35 % | 531/545 |
| 7 | 135 | 317 | 215 | 874 | 6562 | 63,73 % | 80,49 % | 532/545 |
| 8 | 133 | 315 | 215 | 874 | 6514 | 63,96 % | 80,78 % | 532/545 |
| 9 | 112 | 294 | 215 | 874 | 6010 | 66,36 % | 83,82 % | 532/545 |
| 10 | 111 | 294 | 215 | 875 | 5991 | 66,40 % | 83,96 % | 533/545 |
| 11 | 111 | 204 | 125 | 785 | 4821 | 74,01 % | 83,96 % | 533/545 |
| 12 | 101 | 199 | 125 | 790 | 4606 | 74,81 % | 85,40 % | 533/545 |
| 13 | 89 | 187 | 125 | 790 | 4318 | 76,33 % | 87,14 % | 533/545 |
| 14 | 82 | 180 | 125 | 790 | 4150 | 77,22 % | 88,15 % | 533/545 |
| 15 | 68 | 182 | 125 | 806 | 3894 | 77,42 % | 90,17 % | 543/545 |
| 16 | 66 | 180 | 125 | 806 | 3846 | 77,67 % | 90,46 % | 545/545 |
| 17 | 66 | 135 | 80 | 761 | 3261 | 82,26 % | 90,46 % | 545/545 |
| 18 | 66 | 115 | 60 | 741 | 3001 | 84,48 % | 90,46 % | 545/545 |
| 19 | 59 | 108 | 60 | 741 | 2833 | 85,43 % | 91,47 % | 545/545 |
| 20 | 51 | 104 | 60 | 745 | 2661 | 86,04 % | 92,63 % | 545/545 |

### Essais retenus et contre-exemples

| Essai | Mesure et règle de décision | Lignes ACC-01 / 02 / 03 / 04 / 05 / 06 |
|---|---|---:|
| 16 | Retenu. **−48**. Deux civilités retirées et deux prénoms critiques récupérés. Nom court attesté hors de la cible, acteur avec un second constituant organisationnel et prédicat au pluriel. Ni conjonction seule ni intégrité d’un score ne suffisent. Défend contre l’auto-corroboration, l’accord singulier, le rôle organisationnel et la coordination d’objets. | 250 / 392 / 142 / 6 / 8 / 8 |
| 17 | Retenu. **−585**, **−45** lignes : 22 CalendarLinkedDate, 23 TechnicalRecordDate. Les rôles techniques et reprises calendaires ancrées sont admis ; aucun montant supplémentaire préservé dans ce corpus. Rémunérations, comptes, montants hors dispositif sans preuve de rôle, dates médicales et reprises à antécédent différent restent soumis à revue. | 238 / 370 / 131 / 6 / 8 / 8 |
| 18 | Retenu. **−260**, **−20** lignes : 4 documented_exhibit_reference, 13 explicit_department_code, 2 explicit_exhibit_heading, 1 explicit_folio_index. Le texte propose un rôle, la famille de catégories ne contrôle que sa compatibilité. Interdit la préservation en cas de preuve indépendante, de rôle personnel contradictoire ou d’expiration sans en-tête de page attesté. | 218 / 370 / 131 / 6 / 8 / 8 |
| 19 | Retenu. **−168**, **7 exacts supplémentaires**, aucune variation de revue. Les mêmes attestations et les mêmes contre-indices instruisent le bornage et la catégorie. Un conflit non résolu garde le candidat initial ; une graphie identique n’implique jamais une identité commune. | 218 / 370 / 131 / 6 / 8 / 8 |
| 20 | Retenu. **−172**, **8 exacts supplémentaires** et **+4** lignes. Quatre fusions décomposées. Deux propositions disjointes doivent avoir des fonctions compatibles, séparées par une transition contrôlée. Un contre-exemple de tiers organisationnel dans le séparateur a entraîné le resserrement de la règle avant qualification. | 218 / 373 / 132 / 6 / 8 / 8 |

Aucun essai significatif rejeté. Les cinq mécanismes ont baissé la loss. Arrêt après l’essai 20 ; pas de plafond global ni de plateau établi. Les deux objectifs relatifs à S2 sont atteints sur ces témoins : environ **51 % de loss en moins** et **21 lignes de moins**.

### Décomposition de la revue et du résidu

| Nature de la ligne | Total |
|---|---:|
| Mention sensible exacte | 641 |
| Représentation incorrecte recouvrant du sensible | 36 |
| Intersection avec un invariant | 60 |
| Faux positif autonome | 8 |
| Total | 745 |

Chaque ligne est comptée une seule fois : la présence de sensible prime sur l’invariant. Les mentions correctes, les représentations imparfaites du sensible et les invariants n’appellent pas la même correction. La densité est de **40,2 lignes pour 1 000 mots** ; les décisions réelles et les gestes ne sont pas mesurés.

**Aucune omission critique géométrique** (545/545) sur ce corpus. Les deux plages initialement absentes du dossier ACC-03 sont couvertes dès l’essai 16, puis conservées. Les 51 FN exacts restants incluent 17 erreurs de catégorie à bornes exactes, 13 erreurs de bornes à catégorie compatible, 5 mixtes, 8 sans plage retenue mais avec une trace amont, 8 sans trace recouvrante enregistrée. Un faux négatif exact ne signifie pas toujours absence de couverture.

### Indépendance et limites de sécurité

- Une attestation est une paire **occurrence / noyau grammatical en octets UTF-8**. Les attestations de deux rôles concurrents sur la même forme ne sont pas résolues par un vote. Les preuves combinées vérifient que l’occurrence source, son noyau, la cible et son noyau n’intersectent pas les composantes correspondantes de l’autre preuve ; deux fenêtres indistinctes ne peuvent pas se servir d’attestations différentes. L’index conserve les attestations séparées et n’apprend jamais de la sortie ni d’une suggestion. Le rapport enregistre les paires et leurs dépendances quand utilisées pour les corrections nominatives et les récupérations.
- Pour chaque essai, comparaison au socle et au dernier accepté ; vérification directe essai 15 → 20. Aucun octet critique perdu par occurrence, aucun recul sur les 14 plages des regex indépendantes capturées, mandats courriel identiques. Aucune préservation ne touche une vérité sensible ou une protection automatique historique capturée.
- Le rejeu évalue les candidats avant revue. Il ne valide ni la confidentialité après export, ni l’intégralité des règles produit, ni les performances hors de ces dossiers.

### Complexité et suite

Le cycle affine l’index immuable : ensembles d’attestations par graphie/catégorie (insertion et consultation ordonnées), noyaux syntaxiques locaux, concurrence commune entre corrections de catégorie et de bornes, chemins de conservation séparés. Les fusions restent binaires, avec un plafond de 24 lectures locales ; les parcours de conflits restent quadratiques au pire. Pas de nouvelle phase neuronale ni de rapprochement d’identité.

Sept rejeux Linux à chaud, avec réseau bloqué, identiques hors chronométrage : **52.1 ms** médianes de bout en bout pour six dossiers (39.7–103.2 ms), **28.6 ms** cumulées dans le moteur. Compilation exclue. Rustfmt, Clippy strict et 31 tests locaux passent.

Le dernier essai montre encore un gain générique, mais le benchmark partagé est un corpus de développement. Je recommanderais de qualifier le gel sur un lot indépendant avant une nouvelle série de règles. Les 60 invariants restants et les erreurs de représentation sont des gisements distincts. En ergonomie, les 641 lignes correctes ne doivent pas être retirées pour réduire la file : les 81 identités certaines et les 678 occurrences nominatives recensées par Astra justifient d’étudier ensuite le regroupement et les gestes réels. Aucun travail V2.2 ni nouveau lot n’est engagé ici.
