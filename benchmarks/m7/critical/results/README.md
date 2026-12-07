# M7.0 → M7.1 : bilan de qualification

**Verdict.** Le correctif améliore les NIR de FR-PII-Bench et le lot
indépendant. La campagne publique ne trouve ni dégradation sur les documents
déjà exportés ni nouveau blocage. En revanche, **17 des 56 documents
nouvellement exportables contiennent encore une fuite critique annotée**.
L’usage d’OpenPII ne démontre aucun gain sur les permis déjà exposés. La
qualification justifie les progrès mesurés, pas une clôture automatique ni
une garantie de confidentialité.

## Sources et vérifications

- [Rapport public de référence](https://github.com/XavBertrand/pseudocraft/actions/runs/47781583449/artifacts/16045111297)
  et [rapport candidat](https://github.com/XavBertrand/pseudocraft/actions/runs/47792365687/artifacts/16048608074).
  Les 3 143 documents, les identifiants des cas, le SHA-256 du corpus, les
  versions et empreintes ONNX sont identiques. Les arbres Git du merge CI
  de référence et de `master` sont identiques ; de même pour le merge CI
  candidat et son head. Les commits ultérieurs à l’implémentation ne
  modifient pas le moteur.
- Le run candidat a mesuré les 3 143 textes et archivé le rapport complet.
  Sa post-agrégation a échoué car son validateur ne connaissait pas la
  catégorie CNI. Le défaut d’outillage est reproduit puis corrigé sans
  changer ni relancer l’inférence pour construire ce bilan. L’agrégation
  corrigée passe sur le rapport brut archivé. Le résultat n’est pas
  présenté comme une exécution entière de CI réussie.
- [Qualification M7 Windows verte](https://github.com/XavBertrand/pseudocraft/actions/runs/47794183180).
  Aucun changement de GLiNER, du confinement LPAC ou de la logique des
  gardes d’intégrité ; la CNI passe par les contrôles critiques existants.
  Le [lot indépendant](../holdout.sha256) reste figé ; ses erreurs
  individuelles n’ont servi à aucun ajustement.

## Ce que change la baisse de revue

| Corpus | Fuites critiques dans les exports communs (avant → après) | Nouveaux exports | Dont sans résidu annoté | Dont avec fuite critique |
|---|---:|---:|---:|---:|
| FR-PII-Bench | 59 → 41 | 0 | 0 | 0 |
| Gretel | 21 → 20 | 10 | 4 | 2 |
| OpenPII | 494 → 494 | 46 | 16 | 15 |
| Ensemble | 574 → 555 | 56 | 20 | 17 |

La hausse OpenPII de 494 à 509 exports avec fuite critique vient entièrement
de la cohorte nouvellement exportable. Les 11 erreurs techniques OpenPII
concernent exactement les mêmes cas ; aucune garde n’a été relâchée.

Les 314 permis insuffisamment couverts au départ restent insuffisamment
couverts. Les 15 permis résiduels supplémentaires appartiennent aux
nouvelles sorties. Pour les cartes OpenPII, le nombre de résidus est
inchangé (173), avec davantage d’occurrences annotées exportées (203 → 248).

Les corpus publics n’annotent aucun intervalle de texte métier à conserver :
la colonne « pertes métier » n’est donc pas une mesure de sur-masquage pour
ces corpus. Le taux de prédictions sans recouvrement annoté passe de
31,07 % à 31,73 %, principalement sur OpenPII. Le lot indépendant et les
tests dédiés vérifient séparément les montants, dates et références
protégés ; aucune perte n’y a été mesurée.

## Lots internes et indépendants

| Lot | Tentés | Exportés sans résidu / exports | Revues requises | Restaurations exactes |
|---|---:|---:|---:|---:|
| Interne | 42 | 38/41 → 38/41 | 1 → 1 | 41/41 → 41/41 |
| Indépendant | 49 | 20/45 → 38/46 | 4 → 3 | 45/45 → 46/46 |

Lot indépendant : 17 améliorés, 31 stables, 1 nouvellement exportable,
0 dégradé et 0 nouvellement bloqué. Résidus : 25 → 8. Le contrôle
porte sur les annotations disponibles, pas sur toutes les données
sensibles possibles.

## Windows : PDF/OCR jusqu’à l’export

[Référence](https://github.com/XavBertrand/pseudocraft/actions/runs/47781577051/artifacts/16043634386)
et [candidat](https://github.com/XavBertrand/pseudocraft/actions/runs/47789569872/artifacts/16049101291)
s’accordent sur chaque résultat de la sonde : 4/4 exports TXT durables
DPAPI et restaurables, dont 1 PDF natif et 3 sous OCR LPAC. Les quatre
exports correspondent à leurs aperçus ; CER et WER mesurés à zéro.
**6 des 10 surfaces sensibles annotées restent visibles**, à l’identique.
Cette sonde sur quatre PDF synthétiques établit une non-régression de
bout en bout, pas une amélioration de leur confidentialité.

## Matrice par document

[FR-PII-Bench](transitions-fr-pii-bench.tsv) ·
[Gretel](transitions-gretel-fr-finance.tsv) ·
[OpenPII](transitions-openpii-fr.tsv) ·
[Compte rendu JSON agrégé](public-summary.json).

Statuts : E = exporté, R = revue, G = garde, T = erreur technique.
Transitions : A = amélioré, S = stable, D = dégradé, E = nouvellement
exportable, B = nouvellement bloqué. Aucun texte source ni aucune
prédiction individuelle ne figure dans ces fichiers.

## Tables détaillées de la campagne publique

Sans résidu = sans résidu **annoté** ; les blocages ne comptent pas comme des protections.
CNI : les annotations utilisent la catégorie technique `case_id` dans le banc indépendant.
Critiques : tous les résidus annotés du corpus indépendant, grille de risque M7.0 inchangée ailleurs.
Un document exporté est dégradé dès qu’il présente une perte supplémentaire dans une catégorie, même si d’autres catégories s’améliorent.



Corpus SHA-256 : `b39943b9630b5c0518bfbfa2076959809cd293c671bf6ddfa33f858617dd966f`.

| Corpus | Tentés | Exportés | Sans résidu | Résidus | Exports avec fuite critique | Revues | Gardes | Erreurs | Restaurations exactes | Pertes métier |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| Ensemble | 3143 | 2371 → 2427 | 801 → 839 | 2559 → 2608 | 574 → 572 | 761 → 705 | 0 → 0 | 11 → 11 | 2371 → 2427 | 0 → 0 |
| fr-pii-bench | 300 | 290 → 290 | 133 → 151 | 238 → 220 | 59 → 41 | 10 → 10 | 0 → 0 | 0 → 0 | 290 → 290 | 0 → 0 |
| gretel-fr-finance | 443 | 361 → 371 | 224 → 228 | 254 → 262 | 21 → 22 | 82 → 72 | 0 → 0 | 0 → 0 | 361 → 371 | 0 → 0 |
| openpii-fr | 2400 | 1720 → 1766 | 444 → 460 | 2067 → 2126 | 494 → 509 | 669 → 623 | 0 → 0 | 11 → 11 | 1720 → 1766 | 0 → 0 |

| Corpus | Propres / exports | Propres / tentatives | Revue / tentatives | Erreur / tentatives | Prédictions sans recouvrement / prédictions |
|---|---:|---:|---:|---:|---:|
| Ensemble | 33.78 % → 34.57 % | 25.49 % → 26.69 % | 24.21 % → 22.43 % | 0.35 % → 0.35 % | 31.07 % → 31.73 % |
| fr-pii-bench | 45.86 % → 52.07 % | 44.33 % → 50.33 % | 3.33 % → 3.33 % | 0.00 % → 0.00 % | 4.30 % → 4.26 % |
| gretel-fr-finance | 62.05 % → 61.46 % | 50.56 % → 51.47 % | 18.51 % → 16.25 % | 0.00 % → 0.00 % | 49.65 % → 49.44 % |
| openpii-fr | 25.81 % → 26.05 % | 18.50 % → 19.17 % | 27.88 % → 25.96 % | 0.46 % → 0.46 % | 31.16 % → 32.34 % |

Les prédictions sans recouvrement sont un indicateur NER, pas un taux de sur-masquage avéré sur un corpus incomplètement annoté. Les CNI du lot indépendant ne sont pas incluses dans cet indicateur typé. Le nombre de contrôles métier figure dans le JSON.

| Corpus | amélioré | stable | dégradé | nouvellement exportable | nouvellement bloqué |
|---|---:|---:|---:|---:|---:|
| Ensemble | 19 | 3068 | 0 | 56 | 0 |
| fr-pii-bench | 18 | 282 | 0 | 0 | 0 |
| gretel-fr-finance | 1 | 432 | 0 | 10 | 0 |
| openpii-fr | 0 | 2354 | 0 | 46 | 0 |

| Cohorte de référence | Résidus initiaux | Encore insuffisants à l’export | Dont entièrement visibles | Désormais protégés | Revue / garde / erreur |
|---|---:|---:|---:|---:|---:|
| fr-pii-bench | 56 | 38 | 38 | 18 | 0 / 0 / 0 |
| openpii-fr | 314 | 314 | 294 | 0 | 0 / 0 / 0 |

| Corpus et catégorie | Annotés | Exact avant → après | Résidus / ment. exportées avant → après | Visibles avant → après |
|---|---:|---:|---:|---:|
| fr-pii-bench · iban | 131 | 131 → 131 | 0/125 → 0/125 | 0 → 0 |
| fr-pii-bench · nir | 94 | 38 → 56 | 56/94 → 38/94 | 56 → 38 |
| fr-pii-bench · passport | 37 | 37 → 37 | 0/31 → 0/31 | 0 → 0 |
| gretel-fr-finance · credit_card | 14 | 4 → 4 | 1/5 → 1/5 | 1 → 1 |
| gretel-fr-finance · driving_licence | 7 | 0 → 3 | 4/4 → 3/6 | 4 → 3 |
| gretel-fr-finance · iban | 23 | 15 → 15 | 2/15 → 2/15 | 2 → 2 |
| gretel-fr-finance · passport | 15 | 0 → 8 | 2/2 → 2/10 | 2 → 2 |
| openpii-fr · credit_card | 530 | 34 → 86 | 173/203 → 173/248 | 173 → 173 |
| openpii-fr · driving_licence | 485 | 0 → 0 | 314/314 → 329/329 | 294 → 308 |
| openpii-fr · passport | 343 | 234 → 235 | 67/196 → 67/209 | 67 → 67 |

CPU processus (s) : 2230.53 → 2798.68 ; pic RSS (Mio) : 1890.79 → 1891.02 ; médiane/p95 moteur (ms) : 117.69 → 146.71 / 525.19 → 654.49. Mesures descriptives, pas un seuil de performance. Pas de comparaison de processus complet s’il y a découpage. Matériel différent : aucun delta de performance attribuable au moteur.

Aucune nouvelle erreur technique ou d’intégrité observée ; pertes métier non mesurées sur ces corpus publics.

La référence tournait sur un AMD EPYC 9V45 et le candidat sur un Intel
Xeon 6975P-C (quatre CPU virtuels chacun). Les temps ci-dessus sont des
observations de runs, **pas** une mesure d’une régression CPU du moteur.
