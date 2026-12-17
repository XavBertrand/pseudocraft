# M7.2 — Audit et plan, avant tout changement moteur

**Décision demandée :** valider ce plan avant l’implémentation. Branche empilée sur
M7.1 gelé (`bfebc606db912d2a064978c672a84e83367afe7a`, PR #29, non modifiée).
M7.1 est la référence incrémentale, M7.0 (`6cbc253dd1a7666a7221cceda1f58b75e4b96624`)
reste la référence cumulative. Aucun changement de GLiNER, du moteur, des gardes,
de la qualification stricte ou des annotations historiques.

## Données et dénominateurs

Sources : [campagne complète appariée de 3 143 textes](https://github.com/XavBertrand/pseudocraft/actions/runs/47822519955/artifacts/16063625130)
et [qualification interne Windows](https://github.com/XavBertrand/pseudocraft/actions/runs/47822519810/artifacts/16061042364).
La CI publique utilise un commit de fusion éphémère au même arbre que le candidat
gelé. Pour FR-PII-Bench et Gretel, l’audit rattache les occurrences du rapport
au libellé original de la source épinglée, vérifiée par empreinte. Jointure par ID
dérivé par l’adaptateur et offsets UTF-8 d’origine. OpenPII distingue uniquement
`DATE` au sens générique. Les sources synthétiques externes n’ont pas été copiées
dans la branche ; aucun document privé n’a été utilisé.

| Corpus | Date de naissance (M7.0 → M7.1) | SIREN (M7.0 → M7.1) |
|---|---|---|
| Interne, 42 textes | 7/7 exactes, 0/7 résidu exporté, inchangé | 5/5 exacts, 0/5 résidu exporté, inchangé |
| FR-PII-Bench, 300 textes | 0/113 exactes, 113/113 résidus exportés, inchangé | 57/95 exacts, 38/95 résidus exportés, inchangé |
| Gretel-FR-finance, 443 textes | 24 DOB sur 156 dates. 16 en export, dont 8 entièrement protégées et 8 en clair ; 8 en revue, inchangé | Pas d’annotation SIREN |
| OpenPII-FR, 2 400 textes | 2 125 dates génériques, 140 exactes des deux côtés. Dates génériques en clair parmi les occurrences exportées : 1 360/1 445 → 1 425/1 516. Pas de score DOB calculable | Pas d’annotation SIREN |

Le rappel exact inclut les annotations des textes en revue, à la différence de
la protection observée dans l’export. Gretel : la désagrégation des résidus
par DOB est possible par occurrence ; pour la détection exacte, les rapports
existants ne donnent que le total `date` par document. Sur les 24 DOB,
**11 à 15** exactes dans chaque version d’après les bornes par document ; ne pas
présenter la mesure 16/156 des dates génériques comme un rappel DOB. Les
annotations manquantes ne sont ni des fuites démontrées ni des valeurs protégées.
L’interne confirme les formes déjà prises en charge ; il n’évalue pas toutes les variantes.

## Causes

- **FR-PII-Bench, 113 dates valides ignorées.** Toutes ont un libellé inclusif
  `né(e) le`, que la règle gelée `né(?:e)? … le` n’accepte pas. 42 dates à
  barres obliques sont de forme déjà prise en charge ; les 36 dates à points
  et 35 dates avec mois anglais en toutes lettres demandent aussi de traiter
  le format. La correction du libellé seule ne suffit donc pas pour ces 71 cas.
- **FR-PII-Bench, 38 SIREN ignorés.** Les 38 valeurs sont de neuf chiffres
  ASCII (20 compactes, 18 en groupes de trois), toutes compatibles Luhn.
  Elles sont rattachées à un numéro d’immatriculation au RCS sans mot
  `SIREN` ; la règle gelée exige ce libellé direct. Les 57 SIREN sous
  libellé direct ont été détectés et protégés. Cette lacune ne justifie ni de
  relâcher Luhn ni de masquer tout numéro ressemblant à un SIREN.
- **Gretel, 8 résidus annotés DOB, dont 6 dates réelles.** Deux annotations
  couvrent un intitulé ou un emplacement de formulaire, pas la valeur d’une
  date ; les laisser tels quels et ne pas les masquer pour gagner des points.
  Cinq dates calendaires valides sont de forme déjà prise en charge (3 par
  barres, 2 ISO) mais ne satisfont pas la liaison exigée ; l’une n’a pas de
  libellé de naissance explicite à proximité. La sixième est une date
  ordinale française au format `1er <mois> YYYY`, non reconnue même derrière
  un libellé pris en charge. Ces comptes attribuent les échecs au premier
  obstacle prouvé ; ils ne supposent pas que tout échec devienne corrigeable.
- Les traces de sortie classent ces **159 résidus annotés** (113 + 38 + 8)
  comme ignorés, et non comme masquages partiels, substitutions non appliquées
  ou remplacements reprenant l’original. Les règles sont dans
  [rules.rs](https://github.com/XavBertrand/pseudocraft/blob/bfebc606db912d2a064978c672a84e83367afe7a/crates/anonym-core/src/txt/rules.rs).
  [detection.rs](https://github.com/XavBertrand/pseudocraft/blob/bfebc606db912d2a064978c672a84e83367afe7a/crates/anonym-core/src/txt/detection.rs)
  ne demande ni DOB ni SIREN dans les classes GLiNER. Rien ne démontre
  que l’arbitrage ou la réécriture cause les résidus étudiés. Les règles
  existantes peuvent aussi être écartées en présence de plages protégées,
  vérifiées ou soumises à revue ; il ne faut pas relever leur priorité.

## Potentiel, à export constant

Simulation : retirer uniquement les occurrences résiduelles visées, puis
recalculer propreté et criticité avec la politique actuelle ; aucun nouvel
export, blocage ou faux positif supposé. **Plafonds, pas scores mesurés**.

| Corpus | Situation M7.1 | Correction DOB parfaite | Correction SIREN parfaite | Les deux |
|---|---:|---:|---:|---:|
| FR-PII-Bench, sans résidu annoté | 151/290 | 223/290 (+72) | 151/290 (+0) | 261/290 (+110) |
| Gretel, sans résidu annoté | 230/375 | 232/375 (+2) pour les 6 dates réelles | Non mesurable | 232/375 sur les seules valeurs évaluables |
| Interne | Déjà 0 résidu des deux catégories | Pas de gain mesurable, non-régression | Idem | Idem |
| OpenPII | Pas de DOB typées ni de SIREN | Non mesurable | Non mesurable | Non mesurable |

FR-PII-Bench : les 38 SIREN résiduels coexistent avec une DOB résiduelle.
Correction des 42 seules dates à barres, si elles sont toutes protégées :
181/290 exports propres ; 193/290 en ajoutant les 38 SIREN. Le plafond
des deux catégories complètes fait passer les exports critiques FR de 3 à 1 ;
les 20 critiques Gretel restent inchangés selon le contrôle courant. Pour Gretel,
retirer les deux libellés en plus des six dates donnerait artificiellement
234/375 (+4) ; ce n’est pas un objectif moteur. Sur l’ensemble
de la campagne, à données et autres sorties identiques : **892 → 1 004 / 2 455**
sans résidu et **403 → 401 / 2 455** critiques. Ce n’est ni une mesure en production,
ni une résolution des deux blocages OpenPII hérités de M7.1.

## Proposition d’implémentation après validation

1. **Dates : lier d’abord un libellé d’état civil et sa valeur.** Reconnaître
   les formes grammaticales usuelles, y compris inclusives, et accepter
   uniquement une relation bornée et vérifiable. Valider le calendrier.
   Commencer par les formats déjà compris ; ajouter une notation pointée et
   des mois complets non ambigus en contexte explicite, si le parseur et le
   formateur partagent la même représentation du format, avec tests sur le
   jour ordinal et le changement de jour ou de mois. Ne pas deviner jour/mois,
   l’année sur deux chiffres, ni le siècle. Ne pas étendre aux dates de
   facture, de signature, d’audience ou d’entrée en vigueur, ni aux naissances
   métaphoriques de projets ou de sociétés.
2. **SIREN : distinguer la preuve du champ et le format du nombre.** Prendre
   en charge les libellés et rattachements d’immatriculation vérifiables
   (dont registre RCS avec liaison de numéro), sans franchir une autre
   valeur ou colonne. Neuf chiffres complets et contrôle Luhn pour
   l’extension automatique. Ne pas extraire un préfixe de SIRET ; protéger
   les références de dossier, facture, commande et montants de même forme.
   Valeurs explicitement déclarées dont la clé est invalide : mesurer à part ;
   l’échec de la clé ne prouve pas l’insensibilité, mais pas de nouvelle
   politique générique de masquage neutre ou de revue dans M7.2.
3. **Réversibilité et preuves.** Conserver les intervalles UTF-8 de la
   surface originale, normaliser uniquement à des fins d’interprétation et
   réutiliser les substitutions/structures de dictionnaire existantes.
   Vérifier cohérence des répétitions et restitution exacte, y compris
   caractères accentués, espaces Unicode, formats et caractères voisins.
   Utiliser des exemples de développement indépendants du lot figé.
4. **Qualification.** Rejouer M7.0, M7.1 et M7.2 sur le même moteur de mesure,
   modes, modèles et corpus, avec bilan incrémental et cumulatif. Mesurer
   rappel exact, résidus par occurrence et document, couverture, revues,
   erreurs, conservation des contrôles métier et restauration ; ne pas
   masquer un échec en augmentant les revues. Vérifier les quatre PDF
   synthétiques sous Windows jusqu’à l’export. Conserver le même contrôle
   strict : M7.2 contre M7.1 ne doit introduire aucune nouvelle régression ;
   le rapport contre M7.0 doit continuer de montrer les échecs hérités tant
   qu’ils ne sont pas résolus. Ni PR ni contrôle ne sont à merger ni contourner.

## Lot de qualification indépendant figé

`blind-v1/holdout.json`, SHA-256 `91d5b35ffc1c93255a777933db3bc841807e6c3a6a8b9a2350752b654f29fee9`.
44 textes inventés, 16 DOB, 14 valeurs explicitement déclarées SIREN
(dont deux à clé invalide), 53 fragments métier. Comprend des contrastes de
même valeur sous libellé administratif ou métier, des séparateurs Unicode,
des champs absents, des contrôles dans la même phrase, et des cas mixtes.
Les valeurs numériques sont synthétiques, sans rattachement à des entités
réelles. Les intervalles UTF-8 de chaque annotation ont été contrôlés.

Le lot a été conçu séparément de l’audit des échecs et n’a pas été passé au
moteur. Il est gelé avant implémentation ; ne pas consulter ses échecs
individuels pendant la mise au point. Le premier rejeu sert à fixer la
baseline M7.1, puis le même lot à qualifier le candidat ; utiliser le profil
`full` et le provisionnement du [guide existant](../reproduce.md). Détailler
la protection en export, le statut des deux valeurs à clé invalide
séparément, la revue, la restauration exacte et les 53 contrôles métier
avec leur dénominateur évaluable. Ce lot de contrastes n’est pas un échantillon
aléatoire et ne permet pas de généraliser un taux de rappel à la production.
