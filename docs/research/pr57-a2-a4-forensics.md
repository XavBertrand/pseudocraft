# PR57 · recherche A2/A4 sur captures publiques

[Rejeu ciblé vert](https://github.com/XavBertrand/pseudocraft/actions/runs/50473811442) ·
[Agrégat vérifié](https://github.com/XavBertrand/pseudocraft/actions/runs/50473811442/artifacts/17304625444)
· banc `52fd3e2fddb79f1817286e6c2e7cc24962b2e83a`.
A et B identiques au factoriel `af314c7`, plan B1 `0ffd051` inchangé.
Rust rejoue uniquement les TXT et la capture publics scellés ; les annotations ne
sont ouvertes que dans le scoreur. Seuls agrégats, ni graphies, noms, textes,
offsets, nouvelle inférence, ni DEV privé ou VAL/TEST. Rejouer les étapes de
[`pr57-a2-a4-forensics.yml`](../../.github/workflows/pr57-a2-a4-forensics.yml)
pour reproduire. Le test Rust ciblé passe (1 rejeu, 4,43 s).

## A2 · trois contaminations de l'exact littéral

| Dossier | Titulaires Gold | Paires inter-titulaires / intra-titulaires | Indices effectivement lisibles |
|---|---:|---:|---|
| ACC-01 | 7 + 7 | 49 / 42 | 12 fonctions entre parenthèses, 2 appositions. Le texte distingue l'auteur du relevé et la signataire d'une autre note. Une signature abrégée est volontairement non attribuable hors rôle. |
| ACC-02 | 8 + 9 | 72 / 64 | 15 parenthèses, 2 prédicats de rôle. Référence explicite à l'autre personne de même nom et rôle mutuellement exclu dans cette phrase. |
| ACC-03 | 4 + 6 | 24 / 21 | 10 parenthèses. Deux fonctions, mais aucune preuve que les fonctions ne puissent pas être exercées par une même personne. |

Le Gold sépare les 41 mentions en 6 sous-groupes. Les fonctions locales
classent toutes les paires dans la même direction que le Gold (145
incompatibles, 127 compatibles), dans ce corpus construit pour ce contraste.
Grade interprétatif : quatre attributions locales **possibles** avec ancrage
appositif/prédicatif ; 27 rattachements **probables, à revoir** sur ACC‑01/02 ;
10 identités **indécidables automatiquement** sur ACC‑03 malgré des fonctions
lisibles. Une fonction n'est pas un identifiant. Les deux premiers dossiers
permettent d'étudier un verrou de séparation, pas d'accepter automatiquement
le propriétaire des autres répétitions.

Borne hypothétique si l'on séparait et confirmait les deux titulaires de chacun :
12 / 15 / 8 actions, soit 35 au plus, dont 8 sans relation d'altérité démontrée.
Aucune application dans ce banc. Pas de mot-clé de ces dossiers en produit.

Témoins externes fictifs à construire : homonymes explicitement dissociés et
fonctions bornées à la bonne mention ; même personne à deux fonctions simultanées
ou datées ; deux homonymes qui exercent la même fonction ; fonction d'un tiers
adjacent ou citation ; signature abrégée et sans ancre ; association passant par
une troisième mention insuffisamment attribuée (non-transitivité).

## A4 · deux univers distincts

| Type exclusif de ligne hors des propositions A | Lignes |
|---|---:|
| Préservation explicite (faux positif annoté) | 130 |
| Organisation | 89 |
| Bornage ou catégorie incompatibles | 65 |
| Initiales | 45 |
| Patronyme | 38 |
| Prénom seul | 18 |
| Singleton | 6 |
| Variante nominale | 3 |
| Répétition exacte non groupée | 3 |
| Pas de référence, inconnu | 3 |
| Titulaire ambigu ou non scoré | 2 |
| **Total** | **402** |

Par dossier : 138 / 161 / 89 / 5 / 5 / 4. Priorité des classes : conflit de
géométrie ou de préservation, présence/absence d'une référence sensible exacte,
type nominal, forme courte, répétition, variante, singleton. Aucune ligne
d'identifiant sensible/autre exactement classée dans cette partition.
Trois répétitions hors A portent `NonExactNativeRange`. Les 79 aides B sont
un **recouvrement** avec ces lignes, pas un terme à additionner.

| Source des unités d'action O5 encore évitables après A pur | Unités |
|---|---:|
| Organisations | 64 |
| Initiales | 44 |
| Membres de groupes A contaminés non fusionnés | 35 |
| Patronymes | 20 |
| Prénoms seuls | 18 |
| Deux unités A pures sur graphies différentes | 1 |
| **Total** | **182** |

Par dossier : 63 / 75 / 44 / 0 / 0 / 0. Le scoreur refait la jointure à
la cohorte O5 (508 mentions en attente certaines, exactes et éligibles).
Il ne contracte que des groupes A entièrement purs ; un membre d'un groupe
contaminé reste une unité. Par identité, il maintient un représentant,
prioritairement un groupe A pur de plusieurs mentions, puis le plus ancien ;
chaque unité supplémentaire est comptée une seule fois.
Les 182 sont ainsi **431 − 249 actions idéales conditionnelles**, ni une
partition des 402 lignes, ni une réduction observée, ni une preuve d'export.

## Organisation : dénomination complète et forme juridique ne se confondent pas

89 plages organisation exactes B1, 25 titulaires attestés par le Gold.
En ACC-01 à 03, le Gold désigne 76 occurrences en forme complète ; 75
appartiennent à une dénomination complète répétée et produisent 56 excédents
de graphie complète au-delà d'une par dénomination/titulaire. Deux excédents
sont des graphies courtes répétées et six sont dus à des graphies distinctes ;
56 + 2 + 6 = 64. La convention de représentant de la partition O5 donne
55 graphies identiques au représentant et 9 différentes ; ces deux
décompositions ne s'additionnent pas.

Aucun marqueur explicite de forme juridique du lexique inspecté n'est présent
(SAS/SASU/SARL/SA/SCI/SELARL/SELAS/SNC/SCOP/EURL ou formes développées),
ni CID SIREN, SIRET, RCS ou immatriculation d'entreprise annotés ou restitués
par les labels natifs examinés, donc 0 overlap/adjacence à ±40 octets.
Aucun homographe d'organisation ne relie plusieurs titulaires du Gold de ce
panel. Des mots tels que « Société », « Mutuelle » ou « Régie » font partie des
surfaces observées, sans attester une forme juridique compatible. Le cas
« même dénomination complète et forme juridique explicite » représente donc
**0/89 et 0/64**, non une mesure des vrais conflits de forme ou de CID.
Il faut des témoins indépendants : formes identiques et contradictoires,
même dénomination mais deux CIDs, même racine mais deux sociétés, forme
juridique qui qualifie le voisin, CID voisin sans portée déclarée, changement
de statut daté, raison abrégée non rattachée. Pas de fusion par lexique seul.

Sous-audit organisation : générer et vérifier le corpus public avec
`benchmarks/legal-fr-acceptance-v2/corpus.py`, puis exécuter :

```bash
python3 -B benchmarks/identity-oracle/organization_scope_a4.py \
  --capture benchmarks/core-v2/captures/s2-acceptance-v2.json.gz \
  --corpus /chemin/vers/corpus-public-verifie
```
