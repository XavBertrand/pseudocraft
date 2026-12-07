Résultats dérivés du [run consolidé](https://github.com/XavBertrand/pseudocraft/actions/runs/47772222780), sans recalcul des prédictions.

# M7 · Impact des corrections simulées

Simulation sur les résidus déjà observés, pas une exécution d’un moteur corrigé. Le nombre d’exports, les blocages et tous les autres masquages restent constants. La date n’est assimilée à la naissance que si le corpus l’annote ainsi.

## fr-pii-bench

290/300 exports (96.67 %), 10 bloqués pour revue/garde, 0 erreurs sans export.

| Corrections cumulées | Exports sans résidu annoté | Exports sans fuite critique observée |
|---|---:|---:|
| Référence | 133/290 (45.86 %) | 231/290 (79.66 %) |
| nir | 151/290 (52.07 %) | 287/290 (98.97 %) |
| nir + birth_date | 223/290 (76.90 %) | 289/290 (99.66 %) |
| nir + birth_date + siren | 261/290 (90.00 %) | 289/290 (99.66 %) |
| nir + birth_date + siren + address | 273/290 (94.14 %) | 290/290 (100.00 %) |
| nir + birth_date + siren + address + person | 280/290 (96.55 %) | 290/290 (100.00 %) |

| Budget (au plus) | Meilleure combinaison (à égalité : toutes les minimales) | Exports récupérés |
|---:|---|---:|
| 1 | birth_date | +72 |
| 2 | nir + birth_date | +90 |
| 3 | nir + birth_date + siren | +128 |
| 4 | nir + birth_date + siren + address | +140 |
| 5 | nir + birth_date + siren + address + person | +147 |

Combinaison minimale pour maximiser le nombre sans fuite critique : **nir + address** (290/290).

Cooccurrences par export (diagonale = nombre d’exports concernés) :

| Catégorie | address | date | license_plate | nir | organization | person | phone_number | siren |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| address | 13 | 2 | 0 | 0 | 1 | 1 | 0 | 0 |
| date | 2 | 113 | 0 | 38 | 0 | 0 | 1 | 38 |
| license_plate | 0 | 0 | 1 | 0 | 0 | 0 | 0 | 0 |
| nir | 0 | 38 | 0 | 56 | 0 | 0 | 0 | 38 |
| organization | 1 | 0 | 0 | 0 | 6 | 1 | 0 | 0 |
| person | 1 | 0 | 0 | 0 | 1 | 8 | 0 | 0 |
| phone_number | 0 | 1 | 0 | 0 | 0 | 0 | 3 | 0 |
| siren | 0 | 38 | 0 | 38 | 0 | 0 | 0 | 38 |

Hors projection, statut de protection inconnu : FISCAL (55).
Annotées mais aucune détection même partielle : date (113).

## gretel-fr-finance

361/443 exports (81.49 %), 82 bloqués pour revue/garde, 0 erreurs sans export.

| Corrections cumulées | Exports sans résidu annoté | Exports sans fuite critique observée |
|---|---:|---:|
| Référence | 224/361 (62.05 %) | 340/361 (94.18 %) |
| nir | 224/361 (62.05 %) | 340/361 (94.18 %) |
| nir + siren | 224/361 (62.05 %) | 340/361 (94.18 %) |
| nir + siren + address | 238/361 (65.93 %) | 345/361 (95.57 %) |
| nir + siren + address + person | 266/361 (73.68 %) | 345/361 (95.57 %) |

| Budget (au plus) | Meilleure combinaison (à égalité : toutes les minimales) | Exports récupérés |
|---:|---|---:|
| 1 | person | +25 |
| 2 | address + person | +42 |
| 3 | address + person | +42 |
| 4 | address + person | +42 |

Combinaison minimale pour maximiser le nombre sans fuite critique : **address ; person** (345/361).

Cooccurrences par export (diagonale = nombre d’exports concernés) :

| Catégorie | address | credit_card | date | driving_licence | email | employee_id | iban | organization | passport | person | phone_number | username |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| address | 27 | 0 | 5 | 0 | 0 | 1 | 1 | 2 | 1 | 5 | 0 | 0 |
| credit_card | 0 | 1 | 0 | 0 | 0 | 0 | 0 | 0 | 0 | 0 | 0 | 0 |
| date | 5 | 0 | 74 | 1 | 1 | 3 | 0 | 3 | 0 | 9 | 2 | 0 |
| driving_licence | 0 | 0 | 1 | 4 | 0 | 0 | 0 | 0 | 0 | 1 | 0 | 0 |
| email | 0 | 0 | 1 | 0 | 3 | 0 | 0 | 0 | 0 | 0 | 0 | 0 |
| employee_id | 1 | 0 | 3 | 0 | 0 | 8 | 0 | 0 | 0 | 1 | 0 | 0 |
| iban | 1 | 0 | 0 | 0 | 0 | 0 | 1 | 0 | 0 | 0 | 0 | 0 |
| organization | 2 | 0 | 3 | 0 | 0 | 0 | 0 | 9 | 0 | 2 | 0 | 0 |
| passport | 1 | 0 | 0 | 0 | 0 | 0 | 0 | 0 | 2 | 0 | 0 | 1 |
| person | 5 | 0 | 9 | 1 | 0 | 1 | 0 | 2 | 0 | 40 | 0 | 0 |
| phone_number | 0 | 0 | 2 | 0 | 0 | 0 | 0 | 0 | 0 | 0 | 2 | 0 |
| username | 0 | 0 | 0 | 0 | 0 | 0 | 0 | 0 | 1 | 0 | 0 | 2 |

Hors projection, statut de protection inconnu : account_pin (9), api_key (9), bank_routing_number (14), bban (21), credit_card_security_code (8), customer_id (24), date_time (3), ipv4 (15), ipv6 (7), local_latlng (6), password (3), ssn (9), swift_bic_code (18), time (29).
Annotées mais aucune détection même partielle : driving_licence (7), employee_id (12), passport (15).

## openpii-fr

1720/2400 exports (71.67 %), 669 bloqués pour revue/garde, 11 erreurs sans export.

| Corrections cumulées | Exports sans résidu annoté | Exports sans fuite critique observée |
|---|---:|---:|
| Référence | 444/1720 (25.81 %) | 1226/1720 (71.28 %) |
| nir | 444/1720 (25.81 %) | 1226/1720 (71.28 %) |
| nir + siren | 444/1720 (25.81 %) | 1226/1720 (71.28 %) |
| nir + siren + address | 444/1720 (25.81 %) | 1226/1720 (71.28 %) |
| nir + siren + address + person | 450/1720 (26.16 %) | 1228/1720 (71.40 %) |

| Budget (au plus) | Meilleure combinaison (à égalité : toutes les minimales) | Exports récupérés |
|---:|---|---:|
| 1 | person | +6 |
| 2 | person | +6 |
| 3 | person | +6 |
| 4 | person | +6 |

Combinaison minimale pour maximiser le nombre sans fuite critique : **person** (1228/1720).

Cooccurrences par export (diagonale = nombre d’exports concernés) :

| Catégorie | credit_card | date | driving_licence | email | location | passport | person | phone_number |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| credit_card | 165 | 115 | 32 | 0 | 5 | 9 | 6 | 4 |
| date | 115 | 1075 | 200 | 6 | 19 | 43 | 41 | 34 |
| driving_licence | 32 | 200 | 314 | 1 | 3 | 20 | 12 | 7 |
| email | 0 | 6 | 1 | 8 | 0 | 1 | 0 | 0 |
| location | 5 | 19 | 3 | 0 | 23 | 0 | 1 | 2 |
| passport | 9 | 43 | 20 | 1 | 0 | 67 | 2 | 3 |
| person | 6 | 41 | 12 | 0 | 1 | 2 | 53 | 5 |
| phone_number | 4 | 34 | 7 | 0 | 2 | 3 | 5 | 54 |

Hors projection, statut de protection inconnu : AGE (840), BUILDINGNUM (805), GENDER (421), IDCARDNUM (536), SEX (449), SOCIALNUM (458), STREET (813), TAXNUM (389), TITLE (1166), ZIPCODE (784).
Annotées mais aucune détection même partielle : driving_licence (485).
