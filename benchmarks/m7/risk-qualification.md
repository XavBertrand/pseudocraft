# M7 · Indicateurs complémentaires de gravité et analyse NIR

Ces mesures ne modifient ni les prédictions ni les métriques du benchmark.
Les valeurs, documents, alias et dictionnaires ne sont pas publiés. Le
rapport JSON conserve les compteurs d'origine et ajoute `risk_v1` par
corpus ; les résumés Actions en exposent les principaux résultats.

## Gravité et dénominateurs

- **Critique** : résidu évalué dans un NIR, IBAN/compte/carte, passeport,
  permis ou identifiant élève/salarié. Sont aussi classées critiques les
  cooccurrences documentaires **personne + adresse/contact**, et, quand
  le gold l'identifie comme date de naissance, **personne + date de
  naissance** ou **date de naissance + adresse**. Une cooccurrence ne
  prouve pas qu'il s'agit de la même personne ; c'est un signal conservateur.
- **Important** : nom, adresse, contact, plaque ou date de naissance
  résiduelle isolée, sans combinaison critique.
- **Contextuel** : catégories restantes isolées, notamment date générique
  et identifiant d'organisation. Ne pas traiter une date générique comme
  une date de naissance, ni un SIREN seul comme un NIR.
- **Sans résidu annoté** : aucune omission ou substitution insuffisante
  pour les catégories évaluées. Cela ne couvre ni les données hors
  projection du corpus (ex. FISCAL), ni la réidentification. Les documents
  bloqués ou sans export n'entrent jamais au dénominateur des exports.

Le gain théorique d'une correction NIR est la part d'exports qui ont le
NIR **comme seul résidu évalué**. Le calcul garde les décisions de revue,
les autres masquages et le nombre d'exports constants. Les classements
d'impact donnent mentions, exports touchés et exports dont c'est le seul
résidu, par catégorie ou cause. Les effets ne sont pas additionnables si
deux catégories touchent un même export.

La distinction NIR est orthogonale : longueur/clé d'une part, famille de
séparateurs de l'autre. Une clé mod 97 valide ne certifie pas l'attribution
administrative ; une clé invalide n'autorise pas la divulgation. Absence de
cas d'une famille signifie non évaluée, et non « garantie ».

## Diagnostic causal reproductible

```sh
cargo run --release --locked -p anonym-core --example m7_nir_trace -- /chemin/fr-pii-bench.jsonl
```

Cette sonde épingle le JSONL public exact, exécute les règles de production
sans GLiNER pour isoler leur rôle, et compare chaque annotation inchangée à
un essai avec insertion du seul libellé reconnu au même emplacement. Elle
ne remplace pas le benchmark sur le vrai modèle et ne modifie pas le moteur.

Les cas ignorés n'ont produit aucune proposition recouvrant la mention dans
la mesure ONNX. Ils ont une forme compatible avec la détection numérique ;
c'est l'exigence de contexte de la voie de détection qui bloque. Le chemin
générique n'accepte un NIR qu'en répétition d'une occurrence déjà reconnue
par le chemin « champ explicite ». Comme les NIR annotés ne sont présents
qu'une fois, un libellé non reconnu empêche d'atteindre le contrôle de clé.

La sonde a reproduit la bascule en modifiant **seulement le libellé** :

| Contexte | Gold | Règle sur l’original | Règle avec libellé standard ajouté |
|---|---:|---:|---:|
| Bulletin, « n° de sécurité sociale » | 38 | 38 | 38 |
| Contrat, « sécurité sociale sous le n° » | 38 | 0 | 38 |
| Courriel, « numéro de sécu est » | 18 | 0 | 18 |
| Ensemble | 94 | 38 | 94 |

Aucune proposition de revue NIR n’a été générée sur les originaux. Les 94
ont une clé valide : 61 sont séparés par des espaces ASCII et 33 sont
compacts. Les 56 omissions se ventilent en 31 espacées et 25 compactes.
Aucun NIR à clé invalide, incomplet, ni muni d’un séparateur particulier
n’est présent ici. Les tests de classification couvrent ces variantes,
pas la capacité actuelle du moteur à les masquer.

## Résultat mesuré sur les 300 textes juridiques synthétiques

Sur 290 exports, **18 ont le NIR comme seul résidu évalué**. Les 38 autres
fuites de NIR coexistent toutes, dans le document, avec une date de naissance
et un SIREN restés visibles. Sous l'hypothèse où seuls les NIR sont corrigés
et où les autres décisions restent identiques, le taux d'exports sans résidu
annoté passerait de **133/290 (45,86 %) à 151/290 (52,07 %)**, soit
**+6,21 points**. Sur tous les documents tentés : de **133/300 (44,33 %)**
à **151/300 (50,33 %)**. Les 10 blocages sont inchangés. Les champs
`FISCAL` sur ces courriels restent hors projection : ce n'est pas une
assertion d'absence de toute autre donnée personnelle.

**231/290 exports (79,66 %) n'ont pas de fuite critique observée** selon la
grille M7, soit 231/300 (77,00 %) des documents tentés qui ont effectivement
produit un export sans fuite critique observée. Les 59 exports critiques
comprennent 56 identifiants critiques directs (tous NIR) et 3
cooccurrences critiques sans identifiant direct de cette liste
(2 date de naissance + adresse, 1 personne + adresse/contact).
Les 98 autres exports avec résidus ont une gravité importante (93) ou
contextuelle (5). Les 38 NIR avec date de naissance sont déjà comptés dans
les 56, pas en supplément.

### Priorité pour une future PR moteur

| Priorité suggérée | Mention(s) résiduelle(s) | Exports touchés | Exports récupérables par ce seul axe |
|---|---:|---:|---:|
| 1. Libellés NIR non reconnus | 56 | 56 | 18 |
| 2. Détection des dates de naissance | 113 | 113 | 72 |
| 3. Adresses ignorées ou tronquées | 13 | 13 | 10 |
| 4. Noms ignorés | 8 | 8 | 7 |
| 5. SIREN en contexte indirect (avec NIR et DOB) | 38 | 38 | 0 |

Ce classement combine la gravité et les gains marginaux mesurés. Pour la
part opérationnelle, les dates sont le plus grand bloc récupérable à elles
seules. Pour un lot ciblé, modéliser séparément le chevauchement NIR–DOB–SIREN
dans les 38 contrats. Le classement causal global reste **235 mentions
ignorées, 3 masquages partiels, aucune détection non remplacée ni recopie
par la substitution** sur ces données. Les scores et l’annotation d’origine
ne sont pas réécrits.
