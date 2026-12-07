# Première qualification étendue · corpus publics français

Le moteur est inchangé : référence héritée de la PR #27, exécution locale
Linux x64 optimisée et vérification des actifs de production GLiNER/ORT.
Les sources, licences et populations sont dans [le registre](external-sources.md).
Les mesures de temps de la série étendue ne sont pas un classement :
plusieurs travaux locaux partageaient le même hôte.

## Premier résultat complet : FR-PII-Bench (300 textes)

Partition unique publique (`train`), 2 050 mentions dans la taxonomie
de l’évaluateur, 55 annotations `FISCAL` laissées hors projection.
Presidio stock FR 2.2.366 + spaCy 3.8.11 et modèle `fr_core_news_md`
3.8.0, même JSON, même corpus et même scoreur d’appariement ; aucune règle
du comparateur ou du moteur n’a été adaptée à ces résultats.

| Mesure | PseudoCraft | Presidio stock FR |
|---|---:|---:|
| Précision / rappel / F1 exact micro | 95,06 % / 87,32 % / 91,02 % | 25,62 % / 40,10 % / 31,26 % |
| F1 exact sur les 8 classes couvertes par la configuration Presidio | 90,37 % | 36,65 % |
| F1 partiel (appariement un-à-un) | 91,63 % | 39,25 % |
| Sorties effectivement mesurées | 290/300 | 300/300 |
| Sorties sans mention annotée découverte (provenance) | 133/290 | 0/300 |
| Mentions insuffisamment couvertes dans les sorties | 238/2 006 | 929/2 050 |
| Restauration exacte PseudoCraft | 290/290 | non applicable (redaction) |

PseudoCraft a demandé une revue pour 10 documents. Ces 10 cas ne sont ni
comptés comme exports propres ni comme fuites. Le scan de surfaces entières
signale **235 mentions visibles sur 2 006** dans 154 sorties. Le compte est
différent des 238 mentions incomplètement couvertes : le contrôle de plage
compte aussi les masquages partiels.

| Classe | Gold reconnu exactement | Gold dans des sorties | Surfaces PseudoCraft visibles |
|---|---:|---:|---:|
| NIR | 38/94 | 94 | 56 |
| IBAN | 131/131 | 125 | 0 |
| SIREN | 57/95 | 95 | 38 |
| SIRET | 75/75 | 75 | 0 |
| Dates de naissance annotées | 0/113 | 113 | 113 |
| Personnes | 471/488 | 478 | 8 |

Contrôle indépendant des chiffres : les 94 NIR annotés ont une clé mod 97
valide et les 95 SIREN passent Luhn. Les 38 NIR sous le libellé
`n° de sécurité sociale` suivi d’un espace sont couverts ; les 56 autres
utilisent d’autres contextes. Cela indique une forte dépendance au libellé
sur ces gabarits ; ne pas extrapoler à tous les NIR ni traiter un score de
détection élevé comme une garantie de confidentialité.

Les écarts Presidio décrivent le comportement de la **configuration stock FR**
sur ce corpus, pas le plafond de ce moteur. Par exemple, plusieurs faux
positifs de type lieu dénombrés sont hors catégories annotées dans FR-PII-Bench ;
les scores exacts ne constituent pas une vérification sémantique de chaque FP.
La comparaison sur huit classes partage le périmètre de sortie déclaré,
pas l’implémentation des règles ni une parité sur le produit complet.

## Campagne élargie

L’adaptateur a préparé **3 143 documents** : 300 FR-PII-Bench, 443 Gretel FR
et 2 400 OpenPII FR-France, pour **14 399 annotations projetées**. Empreinte
du JSON : `b39943b9630b5c0518bfbfa2076959809cd293c671bf6ddfa33f858617dd966f`.
Aucun doublon exact après normalisation entre les trois sources vérifiées.
Les partitions et gabarits ne sont pas regroupés en un unique score de
classement. Les premières mesures sur 300 cas ci-dessus sont indépendantes
de l’achèvement de la campagne complète.
