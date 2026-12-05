# Exemples générés, toutes données fictives

## stress_scan_skew3-1

### Avant : lecture linéaire

```
Inventaire de simulation
Objet
Pièces
Avoir
Moteur fictif
27
812,91
Boîtier cobalt
63
45,17
Anneau ivoire
82
309,58
Vis amarante
54
672,13
Données de démonstratin entièrement fictives.
```

### Après : hybride, OCR stock

> Couverture ou structure à vérifier : geometrie_ocr_ligne_insuffisante, orientation_non_confirmee.

**Texte non associé au tableau**

```
Inventaire de simulation
Objet
Pièces
Avoir
Moteur fictif
27
812,91
Boîtier cobalt
63
45,17
Anneau ivoire
82
309,58
Vis amarante
54
672,13
Données de démonstratin entièrement fictives.
```

### Repli prudent

> Couverture ou structure à vérifier : geometrie_ocr_ligne_insuffisante, orientation_non_confirmee, repli_sans_structure_certifiee.

**Texte non associé au tableau**

```
Inventaire de simulation
Objet
Pièces
Avoir
Moteur fictif
27
812,91
Boîtier cobalt
63
45,17
Anneau ivoire
82
309,58
Vis amarante
54
672,13
Données de démonstratin entièrement fictives.
```

## stress_scan_interrupted_rule-1

### Avant : lecture linéaire

```
Registre fictif à trait effacé
RéférenceValeurSolde Observation
AX-31169,48614,72Provisoire
BZ-74287,15331,19Écart à examiner
CQ-09418,9252,61 talonnage
DU-62705,6391,47 Conforme
Données de démonstration entièrement fictives.
```

### Après : hybride, OCR stock

- Ligne 1, colonne 1 : Référence
- Ligne 1, colonne 2 : Valeur
- Ligne 1, colonne 3 : Solde
- Ligne 1, colonne 4 : Observation
- Ligne 2, colonne 1 : AX-31
- Ligne 2, colonne 2 : 169,48
- Ligne 2, colonne 3 (fusion 1×2) : 614,72Provisoire
- Ligne 3, colonne 1 : BZ-74
- Ligne 3, colonne 2 : 287,15
- Ligne 3, colonne 3 (fusion 1×2) : 331,19Écart à examiner
- Ligne 4, colonne 1 : CQ-09
- Ligne 4, colonne 2 : 418,92
- Ligne 4, colonne 3 (fusion 1×2) : 52,61  talonnage
- Ligne 5, colonne 1 : DU-62
- Ligne 5, colonne 2 : 705,63
- Ligne 5, colonne 3 (fusion 1×2) : 91,47 Conforme

> Couverture ou structure à vérifier : ecart_relecture_cellules.

**Texte non associé au tableau**

```
Registre fictif à trait effacé
Données de démonstration entièrement fictives.
[Transcription OCR non attribuée]
RéférenceValeurSolde
AX-31169,48614,72Provisoire
BZ-74287,15331,19Écart
CQ-09418,9252,61
DU-62705,6391,47
```

### Repli prudent

> Couverture ou structure à vérifier : ecart_relecture_cellules, repli_sans_structure_certifiee.

**Texte non associé au tableau**

```
Registre fictif à trait effacé
RéférenceValeurSolde Observation
AX-31169,48614,72Provisoire
BZ-74287,15331,19Écart à examiner
CQ-09418,9252,61 talonnage
DU-62705,6391,47 Conforme
Données de démonstration entièrement fictives.
[Relecture des zones : ordre et attribution non vérifiés]
Référence
Valeur
Solde
Observation
AX-31
169,48
614,72Provisoire
BZ-74
287,15
331,19Écart à examiner
CQ-09
418,92
52,61  talonnage
DU-62
705,63
91,47 Conforme
```

## stress_native_sparse_multiline-1

### Avant : lecture linéaire

```
Fournitures de contrôle fictives
Code Description Quantité Contrôle
R-99 Capteur à blanc 607,91
Deuxième mesure
T-38 73 Attente
U-82 Lecteur synthétique 54
V-71 Support rouge 18 519,64
Éprouvette
Données de démonstration entièrement fictives.
```

### Après : hybride, OCR stock

| Code | Description | Quantité | Contrôle |
| --- | --- | --- | --- |
| R-99 | Capteur à blanc<br>Deuxième mesure |  | 607,91 |
| T-38 |  | 73 | Attente |
| U-82 | Lecteur synthétique | 54 |  |
| V-71 | Support rouge | 18 | 519,64 |

> Couverture ou structure à vérifier : hypothese_alignement_sans_bordures.

**Texte non associé au tableau**

```
Fournitures de contrôle fictives
Éprouvette
Données de démonstration entièrement fictives.
```

### Repli prudent

> Couverture ou structure à vérifier : hypothese_alignement_sans_bordures, repli_sans_structure_certifiee.

**Texte non associé au tableau**

```
Fournitures de contrôle fictives
Code Description Quantité Contrôle
R-99 Capteur à blanc 607,91
Deuxième mesure
T-38 73 Attente
U-82 Lecteur synthétique 54
V-71 Support rouge 18 519,64
Éprouvette
Données de démonstration entièrement fictives.
```

## stress_native_form_negative-1

### Avant : lecture linéaire

```
Bordereau de démonstration
Document Révision Diffusion
Exemple 23 Édition 70 Brouillon
Repère Source Nature
Essai 49 Simulation Note courte
Ces champs indépendants constituent un formulaire, pas un tableau.
Données de démonstration entièrement fictives.
```

### Après : hybride, OCR stock

| Document | Révision | Diffusion |
| --- | --- | --- |
| Exemple 23 | Édition 70 | Brouillon |
| Repère | Source | Nature |
| Essai 49 | Simulation | Note courte |

> Couverture ou structure à vérifier : hypothese_alignement_sans_bordures.

**Texte non associé au tableau**

```
Bordereau de démonstration
Ces champs indépendants constituent un formulaire, pas un tableau.
Données de démonstration entièrement fictives.
```

### Repli prudent

> Couverture ou structure à vérifier : hypothese_alignement_sans_bordures, repli_sans_structure_certifiee.

**Texte non associé au tableau**

```
Bordereau de démonstration
Document Révision Diffusion
Exemple 23 Édition 70 Brouillon
Repère Source Nature
Essai 49 Simulation Note courte
Ces champs indépendants constituent un formulaire, pas un tableau.
Données de démonstration entièrement fictives.
```
