# Exemples générés, toutes données fictives

## native_invoice_ruled-1

### Avant : lecture linéaire

```
Facture fictive FAC-701
Référence de contrôle EXT-701, hors du tableau.
Désignation Quantité Prix unitaire Montant
Équerre azur 17 42,31 EUR 719,27 EUR
Carton moka 29 7,62 EUR 220,98 EUR
Kit cuivre 43 9,17 EUR 394,31 EUR
Données de démonstration entièrement fictives.
```

### Après : hybride, OCR stock

| Désignation | Quantité | Prix unitaire | Montant |
| --- | --- | --- | --- |
| Équerre azur | 17 | 42,31 EUR | 719,27 EUR |
| Carton moka | 29 | 7,62 EUR | 220,98 EUR |
| Kit cuivre | 43 | 9,17 EUR | 394,31 EUR |

**Texte non associé au tableau**

```
Facture fictive FAC-701
Référence de contrôle EXT-701, hors du tableau.
Données de démonstration entièrement fictives.
```

## native_merged_multiline-1

### Avant : lecture linéaire

```
Registre fictif à en-têtes groupés
Période Montants cumulés Observation
Entrées Sorties
Lot R-A 903,14 217,36 Contrôle manuel
sur deux lignes
Lot R-B 811,42 319,78 Aucun écart
Lot R-C 745,58 126,89 Estimation
hors simulation
Données de démonstration entièrement fictives.
```

### Après : hybride, OCR stock

- Ligne 1, colonne 1 (fusion 2×1) : Période
- Ligne 1, colonne 2 (fusion 1×2) : Montants cumulés
- Ligne 1, colonne 4 (fusion 2×1) : Observation
- Ligne 2, colonne 2 : Entrées
- Ligne 2, colonne 3 : Sorties
- Ligne 3, colonne 1 : Lot R-A
- Ligne 3, colonne 2 : 903,14
- Ligne 3, colonne 3 : 217,36
- Ligne 3, colonne 4 : Contrôle manuel<br>sur deux lignes
- Ligne 4, colonne 1 : Lot R-B
- Ligne 4, colonne 2 : 811,42
- Ligne 4, colonne 3 : 319,78
- Ligne 4, colonne 4 : Aucun écart
- Ligne 5, colonne 1 : Lot R-C
- Ligne 5, colonne 2 : 745,58
- Ligne 5, colonne 3 : 126,89
- Ligne 5, colonne 4 : Estimation<br>hors simulation

**Texte non associé au tableau**

```
Registre fictif à en-têtes groupés
Données de démonstration entièrement fictives.
```

## scan_salary_borderless-1

### Avant : lecture linéaire

```
Bulletin fictif B-811
Établissement fictif ATELIER ZÉRO. Aucun salarié réel.
Rubrique Base Taux Montant
Salaire de base 148,21 18,23 2701,87
Prime d'essai 2,37 31,45 74,54
Retenue fictive 3,94 12,79 -50,39
Net de démonstration 2726,02
Données de démonstration entièrement fictives.
```

### Après : hybride, OCR stock

| Rubrique | Base | Taux | Montant |
| --- | --- | --- | --- |
| Salaire de base | 148,21 | 18,23 | 2701,87 |
| Prime d'essai | 2,37 | 31,45 | 74,54 |
| Retenue fictive | 3,94 | 12,79 | -50,39 |
| Net de démonstration |  |  | 2726,02 |

> Couverture ou structure à vérifier : hypothese_alignement_sans_bordures.

**Texte non associé au tableau**

```
Bulletin fictif B-811
Établissement fictif ATELIER ZÉRO. Aucun salarié réel.
Données de démonstration entièrement fictives.
```

### Repli prudent

> Couverture ou structure à vérifier : hypothese_alignement_sans_bordures, repli_sans_structure_certifiee.

**Texte non associé au tableau**

```
Bulletin fictif B-811
Établissement fictif ATELIER ZÉRO. Aucun salarié réel.
Rubrique Base Taux Montant
Salaire de base 148,21 18,23 2701,87
Prime d'essai 2,37 31,45 74,54
Retenue fictive 3,94 12,79 -50,39
Net de démonstration 2726,02
Données de démonstration entièrement fictives.
```

## scan_merged_turned90-1

### Avant : lecture linéaire

```
Registre fictif à en-têtes groupés
Période Montants cumulés Observation
Entrées Sorties
Lot R-A 903,14 217,36 Contrôle manuel
sur deux lignes
Lot R-B 811,42 319,78 Aucun écart
Lot R-C 745,58 126,89 Estimation
hors simulation
Données de démonstration entièrement fictives.
```

### Après : hybride, OCR stock

- Ligne 1, colonne 1 (fusion 2×1) : Période
- Ligne 1, colonne 2 (fusion 1×2) : Montants cumulés
- Ligne 1, colonne 4 (fusion 2×1) : Observation
- Ligne 2, colonne 2 : Entrées
- Ligne 2, colonne 3 : Sorties
- Ligne 3, colonne 1 : Lot R-A
- Ligne 3, colonne 2 : 903,14
- Ligne 3, colonne 3 : 217,36
- Ligne 3, colonne 4 : Contrôle manuel<br>sur deux lignes
- Ligne 4, colonne 1 : Lot R-B
- Ligne 4, colonne 2 : 811,42
- Ligne 4, colonne 3 : 319,78
- Ligne 4, colonne 4 : Aucun écart
- Ligne 5, colonne 1 : Lot R-C
- Ligne 5, colonne 2 : 745,58
- Ligne 5, colonne 3 : 126,89
- Ligne 5, colonne 4 : Estimation<br>hors simulation

**Texte non associé au tableau**

```
Registre fictif à en-têtes groupés
Données de démonstration entièrement fictives.
```
