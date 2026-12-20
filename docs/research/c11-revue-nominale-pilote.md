# C11/S2 : correction du bornage nominal et des suggestions locales

Base : `5e6729e7e22b19836e861bc0ba1def37145a6c1a`. Cette passe ne
change ni les poids, ni les seuils, ni les requêtes S2, ni la politique
d’export. Aucune inférence, donnée privée, réserve ou CI complète.

## 1. Rôles documentaires et choix d’identité

- Le diagnostic distingue une graphie réellement employée dans deux
  rôles par des ancres établies, et une ambiguïté qui comprend au moins
  une hypothèse non établie. Ces chiffres sont des indicateurs de rôles,
  pas des nombres de décisions économisables.
- En C11, un champ écrit complet (`Prénom : …` ou `Nom de famille : …`)
  peut lever une hypothèse opposée non établie. Il faut toujours une
  ancre compatible et unique, un périmètre réversible exact et les
  contrôles d’identité existants. Un titre seul ou une répétition ne
  lève pas le veto automatique.
- Une civilité exactement séparée peut désormais permettre d’afficher
  une identité plausible, même si la graphie est aussi connue comme
  prénom. Les incompatibilités de civilité, les rôles familiaux
  non résolus et les conflits de dictionnaire restent des vetos. Pour
  les plages issues d’une civilité recoupée, un groupe réellement
  confirmable garde priorité sur cette option.
- Les nouvelles alternatives sont consultables par occurrence, y compris
  quand une seule est affichée. Elles ne déclenchent pas « associer
  toutes les occurrences », ne changent pas le plan avant confirmation
  et ne confèrent aucune autorisation d’export.

## 2. Civilité et nom composé à partir de fragments

Deux composantes adjacentes et indépendamment admises peuvent être
réunies sous une civilité de la même ligne, même si C11 a aussi produit
un label générique exactement sur un des fragments. Le nouveau score
reste le minimum des deux scores existants. La civilité et la
ponctuation ne sont pas incluses dans le remplacement. Une autre
observation incompatible, un nom complet concurrent, une virgule ou
un saut de ligne entre les fragments empêche cette nouvelle réunion.
Ce correctif ne retire pas les civilités isolées sans preuve que le
nom qui suit reste protégé.

## 3. Qualification et suite

Les témoins incluent faux conflit provenant d’un nom non établi, deux
rôles réellement établis, titulaire familial inconnu, séparation exacte
de civilité, espaces Unicode, particules, et cas contradictoires. Le
témoin combiné de composition échoue avant correction et réussit après,
jusqu’à l’export sous décision explicite et la restauration octet pour
octet. Les chemins sans preuve C11 injectée n’activent pas le nouveau
traitement des rôles.

Sur les six passages du benchmark synthétique antérieur, les lignes de
revue restent à 364 / 367 pour les deux modes d’injection (80 / 105
attributions automatiques correctes, 469/469 protections après les
décisions de test par mode, et 6/6 restaurations exactes). Ces témoins
ne mesurent pas l’effet sur un dossier réel. Les propositions
précédemment bloquées ne sont ni déclarées résolues, ni ouvertes en bloc
à la confirmation. Le résultat réel et Windows restent à mesurer.

Pour la relecture locale : relancer une analyse fraîche avec C11/S2 sans
Qwen et comparer le diagnostic agrégé initial (révision 4 du diagnostic,
identifiant moteur `c11_documentary_v3`). Relever les substitutions,
les lignes en revue, les options individuelles et les membres
effectivement utilisables dans des groupes. Ne pas joindre la source ou
la trace détaillée au dépôt.
