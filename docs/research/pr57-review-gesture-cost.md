# A : coût de contrôle et futur témoin WebView2

Cette estimation prend les groupes blind A+B du run 50472464241, avec scores
Gold ouverts seulement après constitution. Elle suppose une personne
hypothétique qui lit les contextes et identifie **toutes** les propositions
incertaines ; ce taux de réussite n'est pas démontré. Un groupe incertain est
rejeté, toutes ses mentions gardent leurs choix individuels, aucun export n'est
débloqué. Une proposition B est un indice de préservation, pas une décision
supprimée. Pas de temps estimé à partir d'un nombre de gestes.

| Hypothèse d'interaction | Événements ou décisions restants | Écart vs 733 |
|---|---:|---:|
| Titulaires connus par l'oracle, lecture gratuite (ancienne borne) | 484 | −249 |
| Contextes affichés sans clic, 5 rejets explicites | 489 | −244 |
| Un geste pour ouvrir chaque groupe, contextes ensuite visibles | 531 | −202 |
| En plus, un geste pour déplier chacun des 331 contextes | 862 | +129 |

Ne pas interpréter ces écarts comme des gains UI mesurés. Les 733 sont des
décisions Rust, pas le total de clics du parcours actuel. Les mesures comparatives
du scénario devront inclure les gestes **des deux interfaces**. La lecture
des 331 contextes peut rester coûteuse, même sans clic. Les 3 groupes
contaminés comportent 19 membres au minimum à retirer de l'hypothèse
initiale de propriétaire majoritaire : min(7,7)+min(8,9)+min(4,6).
Ce n'est pas un nombre de clics ; un geste groupé peut retirer plusieurs
membres. Les 2 groupes non scorés sont traités comme non confirmables dans
ces scénarios, sans supposer qu'ils sont incorrects.

## Témoin WebView2 à préparer après la qualification algorithmique

- Corpus fictif autonome, observations injectées et identités connues avant
  lancement : groupe pur multi-occurrences ; groupe contaminé à deux
  homonymes de même civilité ; membre à date de naissance explicitement
  contradictoire ; et membre sans preuve suffisante. Préserver une référence
  de pièce vérifiable, un identifiant obligatoire et un IBAN. Aucun modèle.
- Parcours de référence : ouvrir le dossier ; traiter individuellement les
  mêmes mentions avec le même script de réponses, publier uniquement si
  autorisé, redémarrer et restaurer le texte exact.
- Parcours groupes : ouvrir une carte ; lire les contextes ; confirmer le
  groupe pur ; retirer des membres du groupe contaminé puis les réaffecter
  ou les séparer ; contrôler qu'ils restent obligatoires ; modifier une
  attribution validée puis l'annuler ; provoquer un conflit de révision ;
  publier et redémarrer, comparer toutes les restaurations aux octets
  originaux, jamais de sortie si une décision obligatoire manque.
- Compter activation du groupe, dépliage de contexte, actions de
  sélection/retrait, confirmations, annulations, réouvertures, corrections
  et tentatives réellement rejetées ; séparer clavier et pointeur, et
  inclure le coût de rattrapage si une proposition a dû être annulée.
  Une preuve de Rust valide implique la relecture des gardes, jamais la
  confiance dans un bouton ni dans un état JS.
- Les gestes WebDriver ne mesurent pas la durée ni la qualité de vérification
  humaine. Pour cette mesure, prévoir ensuite une évaluation contrebalancée
  sur dossiers comparables, mêmes contrats de sécurité et édition, traces
  locales agrégées et aucune donnée personnelle envoyée dans des logs.

## Reproduction du modèle de gestes

```sh
python3 -B charge.py /chemin/pr57-factorial-public-aggregate.json
```

Entrée officielle : run 50472464241, artifact 17303482940, SHA-256 JSON
3411bdd8e9f32a13286563924cb8411967fe0f4e868eca3942ddd5ecaee52ae6.

## Politique sans oracle de vérification

Si aucune proposition ne peut être vérifiée et que l'utilisateur peut les
ignorer, la référence reste 733 décisions. Ouvrir puis rejeter les 42 groupes
sans en confirmer aucun porterait le budget de scénario à 817 événements.
À l'inverse, approuver tout sans lire donnerait artificiellement 444 actes
mais introduirait **3 groupes dont on sait qu'ils sont contaminés** et 145
paires incorrectes ; 2 groupes supplémentaires restent non scorés. Cette
stratégie est exclue, même si sa charge paraît basse.

Le scénario UI doit consigner les décisions **avant** d'ouvrir l'oracle, et
appliquer le même contrôle postérieur aux actes individuels et groupés.
Une personne qui ne sait pas doit pouvoir laisser la décision ouverte ou
revenir à la voie individuelle. Les éventuels gestes de correction après
une mauvaise confirmation sont enregistrés séparément ; aucune valeur n'en
est déduite des agrégats actuels.
