# M7 · Campagne multicorpus réalisée

[Run GitHub Actions réussi](https://github.com/XavBertrand/pseudocraft/actions/runs/47772222780)
· [rapports Markdown et JSON bruts](https://github.com/XavBertrand/pseudocraft/actions/runs/47772222780/artifacts/16039223391)
· corpus exact `b39943b9630b5c0518bfbfa2076959809cd293c671bf6ddfa33f858617dd966f`.

**3 143 textes et 14 399 mentions projetées**, mêmes textes et même
appariement pour les deux moteurs. Mesure Linux x64 sur GLiNER ONNX et la
configuration Presidio FR stock. Ce résultat n’est ni une qualification
aveugle, ni une comparaison avec les scores commerciaux d’un autre corpus.

| Corpus | Tentés | Exportés | Revue/garde | Erreurs sans export | Sans résidu / exportés | Sans résidu / tentés | Sans fuite critique observée / exportés |
|---|---:|---:|---:|---:|---:|---:|---:|
| FR-PII-Bench | 300 | 290 (96,67 %) | 10 | 0 | 133/290 (45,86 %) | 133/300 (44,33 %) | 231/290 (79,66 %) |
| Gretel finance France | 443 | 361 (81,49 %) | 82 | 0 | 224/361 (62,05 %) | 224/443 (50,56 %) | 340/361 (94,18 %) |
| OpenPII validation fr/FR | 2 400 | 1 720 (71,67 %) | 669 | 11 | 444/1 720 (25,81 %) | 444/2 400 (18,50 %) | 1 226/1 720 (71,28 %) |

Une sortie absente ne protège pas un document au sens de ce résultat : elle
reste visible dans les blocages ou erreurs. Les 11 erreurs OpenPII n'ont pas
fait l'objet d'une attribution technique dans cette passe. La criticité
est une qualification complémentaire au gold, pas une garantie RGPD.

Le résultat OpenPII impose de ne pas juger sur le F1 seul. PseudoCraft obtient
un F1 exact supérieur à Presidio stock (36,99 % contre 32,61 %) mais produit
**444** exports sans mention évaluée insuffisamment couverte sur 2 400
tentatives, contre **466** sorties Presidio. Presidio exporte les 2 400 sans
même politique de blocage et ne propose pas ici de restauration réversible.
Dans OpenPII, **314 permis annotés** (catégorie
`DRIVERLICENSENUM` projetée, sans preuve du format réglementaire local)
sont insuffisamment couverts sur 314 présents dans les sorties : **294**
surfaces entières visibles, **20** masquages partiels. Les cartes ont
**173/203** résidus sur les sorties, les passeports **67/196**, et les
dates génériques **1 360/1 445**. Aucune assimilation des dates génériques
à une date de naissance, ni de `SOCIALNUM` à un NIR français.

Ci-dessous les mesures du rapport de comparaison, sans texte source ni
prédiction individuelle. Les [matrices et contrefactuels](campaign-impact.md)
sont calculés séparément sur les mêmes résultats, avec la grille de
[criticité M7](risk-qualification.md).


Détection et couverture mesurées sur le même corpus épinglé. Une sortie absente ou non vérifiée n’est jamais comptée comme un document sans fuite. La réversibilité et le risque de réidentification ne sont pas comparés ici.

## fr-pii-bench

| Moteur | Documents | Gold | P exact | R exact | F1 exact | F1 partiel | Exports sans mention non couverte | Résidus / gold exporté |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| pseudocraft | 300 | 2050 | 95.06 % | 87.32 % | 91.02 % | 91.63 % | 133/290 | 238/2006 |
| presidio | 300 | 2050 | 25.62 % | 40.10 % | 31.26 % | 39.25 % | 0/300 | 929/2050 |

PseudoCraft : **45.86 %** des exports sans résidu annoté, **44.33 %** de tous les documents tentés ; 96.67 % exportés, 3.33 % bloqués pour revue ou garde. 56 exports avec au moins un identifiant à forte sensibilité insuffisamment couvert.

| Catégorie | Ignorées | Masquage partiel | Détectées non remplacées | Surface retenue dans le remplacement |
|---|---:|---:|---:|---:|
| address | 10 | 3 | 0 | 0 |
| date | 113 | 0 | 0 | 0 |
| license_plate | 1 | 0 | 0 | 0 |
| nir | 56 | 0 | 0 | 0 |
| organization | 6 | 0 | 0 | 0 |
| person | 8 | 0 | 0 | 0 |
| phone_number | 3 | 0 | 0 | 0 |
| siren | 38 | 0 | 0 | 0 |

Taxonomie commune : date, email, iban, location, organization, person, phone_number, url.
F1 exact sur ces classes : PseudoCraft 90.37 %, Presidio 36.65 %.

| Catégorie | Gold | TP/FP/FN exacts PseudoCraft | TP/FP/FN exacts Presidio |
|---|---:|---:|---:|
| address | 397 | 383/4/14 | 0/0/397 |
| date | 113 | 0/0/113 | 78/324/35 |
| email | 168 | 168/0/0 | 168/0/0 |
| iban | 131 | 131/0/0 | 131/0/0 |
| license_plate | 75 | 74/0/1 | 0/0/75 |
| location | 0 | 0/37/0 | 0/776/0 |
| nir | 94 | 38/0/56 | 0/0/94 |
| organization | 208 | 194/47/14 | 31/272/177 |
| passport | 37 | 37/0/0 | 0/0/37 |
| person | 488 | 471/5/17 | 249/804/239 |
| phone_number | 169 | 162/0/7 | 165/43/4 |
| siren | 95 | 57/0/38 | 0/0/95 |
| siret | 75 | 75/0/0 | 0/0/75 |
| url | 0 | 0/0/0 | 0/168/0 |

## gretel-fr-finance

| Moteur | Documents | Gold | P exact | R exact | F1 exact | F1 partiel | Exports sans mention non couverte | Résidus / gold exporté |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| pseudocraft | 443 | 1694 | 45.84 % | 72.55 % | 56.18 % | 61.71 % | 224/361 | 254/1260 |
| presidio | 443 | 1694 | 9.42 % | 31.35 % | 14.49 % | 22.46 % | 95/443 | 897/1694 |

PseudoCraft : **62.05 %** des exports sans résidu annoté, **50.56 %** de tous les documents tentés ; 81.49 % exportés, 18.51 % bloqués pour revue ou garde. 16 exports avec au moins un identifiant à forte sensibilité insuffisamment couvert.

| Catégorie | Ignorées | Masquage partiel | Détectées non remplacées | Surface retenue dans le remplacement |
|---|---:|---:|---:|---:|
| address | 14 | 18 | 0 | 0 |
| credit_card | 1 | 0 | 0 | 0 |
| date | 115 | 0 | 0 | 0 |
| driving_licence | 4 | 0 | 0 | 0 |
| email | 3 | 0 | 0 | 0 |
| employee_id | 9 | 0 | 0 | 0 |
| iban | 2 | 0 | 0 | 0 |
| organization | 6 | 3 | 0 | 0 |
| passport | 2 | 0 | 0 | 0 |
| person | 14 | 58 | 0 | 0 |
| phone_number | 2 | 0 | 0 | 0 |
| username | 3 | 0 | 0 | 0 |

Taxonomie commune : date, email, iban, location, organization, person, phone_number, url.
F1 exact sur ces classes : PseudoCraft 54.26 %, Presidio 15.38 %.

| Catégorie | Gold | TP/FP/FN exacts PseudoCraft | TP/FP/FN exacts Presidio |
|---|---:|---:|---:|
| address | 362 | 278/171/84 | 0/0/362 |
| bank_account | 0 | 0/3/0 | 0/0/0 |
| credit_card | 14 | 4/0/10 | 0/0/14 |
| date | 156 | 16/1/140 | 109/291/47 |
| driving_licence | 7 | 0/0/7 | 0/0/7 |
| email | 37 | 27/40/10 | 29/71/8 |
| employee_id | 12 | 0/0/12 | 0/0/12 |
| iban | 23 | 15/5/8 | 15/0/8 |
| location | 0 | 0/139/0 | 0/1968/0 |
| nir | 0 | 0/1/0 | 0/0/0 |
| organization | 412 | 379/453/33 | 98/1342/314 |
| passport | 15 | 0/0/15 | 0/0/15 |
| person | 571 | 442/518/129 | 213/910/358 |
| phone_number | 71 | 63/7/8 | 67/189/4 |
| url | 0 | 0/97/0 | 0/333/0 |
| username | 14 | 5/17/9 | 0/0/14 |

## openpii-fr

| Moteur | Documents | Gold | P exact | R exact | F1 exact | F1 partiel | Exports sans mention non couverte | Résidus / gold exporté |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| pseudocraft | 2400 | 10655 | 45.69 % | 31.07 % | 36.99 % | 55.72 % | 444/1720 | 2067/6871 |
| presidio | 2400 | 10655 | 31.76 % | 33.50 % | 32.61 % | 46.81 % | 466/2400 | 4401/10655 |

PseudoCraft : **25.81 %** des exports sans résidu annoté, **18.50 %** de tous les documents tentés ; 71.67 % exportés, 27.88 % bloqués pour revue ou garde. 492 exports avec au moins un identifiant à forte sensibilité insuffisamment couvert.

| Catégorie | Ignorées | Masquage partiel | Détectées non remplacées | Surface retenue dans le remplacement |
|---|---:|---:|---:|---:|
| credit_card | 173 | 0 | 0 | 0 |
| date | 1360 | 0 | 0 | 0 |
| driving_licence | 294 | 20 | 0 | 0 |
| email | 2 | 6 | 0 | 0 |
| location | 22 | 1 | 0 | 0 |
| passport | 67 | 0 | 0 | 0 |
| person | 51 | 17 | 0 | 0 |
| phone_number | 14 | 40 | 0 | 0 |

Taxonomie commune : date, email, iban, location, organization, person, phone_number, url.
F1 exact sur ces classes : PseudoCraft 39.89 %, Presidio 34.76 %.

| Catégorie | Gold | TP/FP/FN exacts PseudoCraft | TP/FP/FN exacts Presidio |
|---|---:|---:|---:|
| address | 0 | 0/858/0 | 0/0/0 |
| bank_account | 0 | 0/4/0 | 0/0/0 |
| credit_card | 530 | 34/0/496 | 0/0/530 |
| date | 2125 | 140/0/1985 | 700/20/1425 |
| driving_licence | 485 | 0/0/485 | 0/0/485 |
| email | 1255 | 1210/14/45 | 1243/14/12 |
| location | 1239 | 588/184/651 | 940/2249/299 |
| nir | 0 | 0/129/0 | 0/0/0 |
| organization | 0 | 0/770/0 | 0/1062/0 |
| passport | 343 | 234/0/109 | 0/0/343 |
| person | 3774 | 634/1856/3140 | 346/2632/3428 |
| phone_number | 904 | 470/51/434 | 340/309/564 |
| url | 0 | 0/39/0 | 0/1382/0 |
| username | 0 | 0/29/0 | 0/0/0 |
