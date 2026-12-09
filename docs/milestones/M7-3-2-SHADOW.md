# M7.3.2 — Résolveur en mode ombre

Le rapport compare **les mêmes intervalles et les mêmes preuves** à la sortie
d'une seule passe du moteur. Il n'est ni un plan de revue accepté ni un export :
aucun rattachement du mode ombre n'est appliqué, y compris si le rapport propose
de résoudre un conflit. GLiNER, les règles, les validations et le dictionnaire
ne changent pas. Cette expérimentation n'ajoute ni dépendance ni stockage.

## Politique expérimentale

- La graphie sert à chercher des propriétaires possibles, jamais à les unir.
  Le diagnostic retient séparément les incompatibilités explicites, les
  contre-indices (par exemple une civilité discordante), les empêchements
  techniques du dictionnaire et l'insuffisance de preuves.
- Un lien proposé doit viser une seule ancre d'identité présente dans le plan
  actuel, avec un ancrage local corroboré (liste d'alias délimitée, rôle local
  déjà observé par le moteur, ou civilité locale compatible avec une ancre
  forte indépendante). L'historique, une graphie unique ou le simple passage
  d'un filtre n'autorisent pas un lien. Une civilité discordante n'est pas un
  veto dur. Un choix contextuel n'est proposé qu'avec un indice local
  indépendant, ou si le moteur avait déjà proposé le lien localement et
  si les civilités explicites de deux ancres distinctes le départagent.
  Une possibilité insuffisamment évaluée reste ouverte. Une forme courte
  générée sans ancre, sans preuve et absente du plan de revue n'est pas
  assimilée à un propriétaire indépendant.
- Pas de rapprochement général des ancres ni de transitivité par graphie.
  Seules les mentions complètes portant chacune le même rôle et une référence
  explicite au même dossier, dans la même proposition grammaticale, peuvent
  être reliées dans un sous-groupe ombre. Si une ancre n'a pas cette preuve ou
  si les rôles se contredisent dans un même dossier, aucune partition n'est
  proposée pour cette clé. Deux dossiers distincts ne constituent pas une
  preuve absolue de personnes distinctes ; le mode ombre évite de relier leurs
  groupes. La clé canonique de production ne représente pas encore ces
  sous-groupes en toute sûreté : rien n'est écrit dans le dictionnaire.
  Une occurrence dont l'ancienne association n'est pas corroborée peut produire
  une abstention supplémentaire. Le comportement effectif reste inchangé.
- Portée : personnes et organisations. Les autres catégories gardent les
  résultats habituels mais ne sont pas incluses dans les mesures ombre. Si
  la trace est tronquée, si elle ne correspond pas au plan ou si un intervalle
  est dupliqué, aucun verdict d'attribution ombre n'est produit.
- Les index déterministes sont linéaires en mémoire dans la taille de la trace
  bornée (12 000 événements) et coûtent O(E log E). Le calcul de score de paires
  est indépendant du résolveur et quadratique dans le lot annoté (4 096 bornes
  maximum, une annotation ciblée est recommandée).

## Rejeu et confidentialité

Ajouter `--shadow` à la commande du [diagnostic local](M7-3-LOCAL-DIAGNOSTIC.md)
sur WSL ou Windows. Garder le document, les actifs vérifiés et les annotations
dans un espace local non synchronisé, hors Git ; utiliser un nouveau répertoire
de sortie privé. Sans `--private-report`, seul `identity-aggregate.json` est
écrit. Le rapport détaillé opt-in est confidentiel ; ne pas le joindre aux
artefacts, aux logs ou à une PR.

Pour évaluer le dossier réel, annoter 3 à 5 identités (occurrences corroborées,
variantes difficiles, au moins une ambiguïté). Attribuer le même numéro de
référence aux occurrences certaines d'une personne et des numéros différents
aux personnes distinctes. Ne pas attribuer de numéro en cas d'indétermination.
Figer `GOLD.json` indépendamment des propositions et ajouter
`--gold /chemin/prive/GOLD.json`. Le moteur ne lit pas les propriétaires
annotés : ils servent seulement au calcul des scores. Garder les mêmes octets,
actifs et annotations à chaque comparaison ; aucune annotation exhaustive
n'est nécessaire.

```bash
OUT="$(mktemp -d "$HOME/pc-m732.XXXXXXXX")"
./scripts/run-m73-identity-diagnostic.sh --txt "$TXT" --models "$MODELS" \
  --ort "$ORT" --shadow --out "$OUT"
```

Sous Windows, ajouter le même drapeau à la commande de l'exécutable natif
`m73-identity-diagnostic.exe` documentée dans le diagnostic local. Pour les
**huit cas publics** uniquement :

```bash
python benchmarks/m7/identity-diagnostic/shadow_public.py "$DIAGNOSTIC" \
  --models "$MODELS" --ort "$ORT"
```

Omettre les deux options modèle pour ne rejouer que l'oracle des mentions
exactes. Les seize cas indépendants restent exclusivement réservés à Codex.

## Lire les chiffres

Les décisions en revue avant le mode ombre se répartissent en propositions,
ambiguïtés concurrentes persistantes et abstentions faute de preuve suffisante.
Les abstentions supplémentaires sont comptées séparément parmi les
rattachements jusque-là effectifs. Les propositions ne sont pas des décisions
correctes sans validation : pour le score, une proposition n'est jugée que si
l'occurrence **et** son ancre ont été annotées. Les paires ont des
dénominateurs fixes, avec les cas non détectés ou non résolus comptés
séparément. Rapporter les liens corrects préservés, perdus et gagnés ; ne pas
confondre moins de fausses fusions avec une meilleure couverture. Les mesures
CPU du mode ombre excluent le chargement du modèle ; le pic mémoire est celui
du processus entier, pas celui de l'algorithme isolé. Un passage n'établit pas
un gain de performance.

## Pourquoi le premier essai perdait 20 liens

Sur les huit cas publics avec oracle de mentions exactes (27 paires de même
identité, 12 d'identités différentes), les **20 bons liens** de la référence
se retrouvent sous une clé ayant plusieurs ancres. Dans la première version,
cette seule condition interdisait tout rattachement. Elle confondait deux
mentions complètes répétées avec deux personnes distinctes.

- **11 liens entre mentions complètes.** Le filtre local et la proposition
  historique étaient déjà tracés. L'exclusion des formes complètes ignorait
  ces éléments. Attention : pour les homonymes exacts, ces mêmes événements
  existaient sur les 2 bons liens et les 4 mauvaises fusions. Ils ne
  contenaient pas le rôle et la référence de dossier à chaque occurrence :
  le contexte original apporte ici une preuve qui n'était pas transmise au
  mode ombre. Sans celle-ci, la graphie seule reste insuffisante.
- **9 liens entre mention courte et complète.** Cinq disposaient déjà d'une
  civilité concordante, mais ne pouvaient pas pointer vers une ancre unique.
  Pour les quatre autres, le filtre historique passait et le rattachement
  avait été proposé, sans preuve de civilité ni de contexte indépendant que
  la trace permette d'attribuer à une ancre précise. Cela ne démontre ni
  incompatibilité ni fausseté du lien.
- **Incompatibilité et représentation.** Aucun de ces 20 bons liens n'est
  expliqué par un veto explicite observé sur le bon propriétaire. Certains
  rivaux étaient de simples entrées lexicales sans ancre. Les deux personnes
  homonymes partageaient la même clé canonique dans le dictionnaire effectif ;
  les sous-groupes proposés ne sont utilisables que dans le rapport ombre.

| Huit cas publics, oracle | Moteur actuel | Ombre initiale | Ombre v2 |
| --- | ---: | ---: | ---: |
| Liens corrects au total (27 paires positives) | 20 | 0 | 4 |
| Liens historiques corrects confirmés | 20 | 0 | 2 |
| Liens corrects gagnés | 0 | 0 | 2 |
| Fausses fusions (12 paires négatives) | 4 | 0 | 0 |
| Paires positives non résolues | 2 | 27 | 23 |
| Décisions existantes avec proposition | 0 | 0 | 2 |
| Abstentions supplémentaires | 0 | 23 | 19 |

La v2 préserve deux liens par rôle et dossier, et retrouve deux propositions
locales précédemment révoquées. Ces propositions sont correctes sur les
annotations publiques, pas encore sur un lot indépendant. **18 des 20 liens
historiques corrects restent non confirmés : ne pas activer ce résolveur.**

## Comparaison incrémentale : préserver avant de réexaminer

`--shadow` calcule désormais les deux variantes sur **la même passe**. La
rubrique `shadow.metrics` reste la mesure stricte. La rubrique
`shadow.incremental.metrics` montre une politique qui part des liens actuels
et ne rouvre que les cas signalés : rejet local du propriétaire, concurrent
ancré, révocation, séparation explicite, civilités incompatibles ou dossiers
explicitement distincts. En présence d'un de ces signaux, elle n'hérite
pas aveuglément du rattachement. Elle réutilise les liens corroborés de la
variante stricte et garde à part les sous-groupes déjà étayés.

Sans signal, un rattachement historique peut être **laissé en place sans
nouvelle validation**. Il n'est ni un nouveau lien, ni une preuve, ni une
amélioration de la justesse. Une nouvelle proposition ne peut pas traverser
un groupe comportant de tels liens non vérifiés. Les comparaisons annotées
séparent les bonnes et les mauvaises paires héritées des liens étayés.
L'absence de signal n'exclut pas un homonyme caché. Ce test n'autorise aucune
modification du plan de production.

### Annoter 3 à 5 identités avec un tableau local

1. Dans un dossier local hors Git et hors synchronisation, créer `graphies.txt`
   en UTF-8 : une graphie par ligne. Reprendre en priorité les prénoms, noms et
   variantes qui posaient problème dans les premiers essais, et inclure au
   moins un homonyme et un cas sans attribution certaine. Choisir ces
   graphies avant de regarder les propositions d'identité du moteur.
2. Préparer `ANNOTATIONS.csv` directement depuis le TXT original (pas besoin
   de rapport privé ni d'inférence). Exemple WSL, avec des chemins privés :
   ```bash
   OUT="$(mktemp -d "$HOME/pc-annotations.XXXXXXXX")"
   A=benchmarks/m7/identity-diagnostic/analyze.py
   python3 "$A" --txt "$TXT" --queries "$GRAPHIES" --make-table --out "$OUT"
   ```
   Sous Windows natif, utiliser les mêmes arguments avec `py -3.11`,
   un dossier local déjà créé et des chemins PowerShell entre guillemets.
3. Dans Excel ou LibreOffice, remplir **uniquement Identité** : même numéro
   pour la même personne, numéro différent pour un homonyme, `?` si le
   contexte ne permet pas de trancher ; vide pour une ligne hors échantillon.
   Garder toutes les lignes et enregistrer en **CSV UTF-8**. Aucun offset à
   saisir. Le contexte est celui de l'original, sans prédiction du moteur.
4. Importer le tableau et rejouer le diagnostic avec
   `--shadow --gold "$OUT/GOLD.json"` :
   ```bash
   python3 "$A" --txt "$TXT" --queries "$GRAPHIES" \
     --table-import "$OUT/ANNOTATIONS.csv" --out "$OUT"
   ```
   L'import vérifie le TXT exact, les colonnes et les lignes, puis produit
   `GOLD.json`. Ne partager que `identity-aggregate.json`, pas le CSV,
   le fichier de graphies, l'original ou les annotations.

| Huit cas publics, oracle | Moteur actuel | Ombre stricte v2 | Ombre incrémentale |
| --- | ---: | ---: | ---: |
| Liens corrects au total (27 paires de même identité) | 20 | 4 | 22 |
| Dont liens corrects étayés par les preuves de l'ombre | n/a | 4 | 4 |
| Dont liens corrects repris sans nouvelle preuve | n/a | 0 | 18 |
| Fausses fusions (12 paires d'identités différentes) | 4 | 0 | 0 |
| Fausses séparations | 5 | 0 | 5 |
| Paires positives non résolues | 2 | 23 | 0 |
| Décisions existantes avec proposition | 0 | 2 | 2 |
| Abstentions supplémentaires | 0 | 19 | 0 |

Les deux propositions sur décisions existantes sont confirmées sur les
annotations publiques, sans nouveau lien à partir d'un groupe hérité non
vérifié. Les 18 bons liens repris ne sont pas des gains de résolution.
Aucun verdict d'activation n'est établi par les huit cas de développement.

## Expérience lexicale locale

Ajouter `--lexical` à la commande existante `--shadow --gold "$OUT/GOLD.json"`
pour comparer les quatre projections sur une seule détection. Aucun
nouvel outil, format d’annotation ou fichier privé n’est nécessaire. Transmettre
seulement `identity-aggregate.json`. Le moteur de production ne lit ni le
prototype ni les annotations. Ne pas utiliser le lot indépendant de seize
documents pour cette expérience.

Pour les huit cas publics :

```bash
python benchmarks/m7/identity-diagnostic/shadow_public.py "$DIAGNOSTIC" \
  --models "$MODELS" --ort "$ORT" --lexical
```

`lexical_experiment.reference_coverage` compare le nombre de mentions
**personne** dont toutes les lettres sont couvertes, dont une partie est
couverte, ou qui restent entièrement non couvertes. Une occurrence annotée
`?` reste sensible même si son propriétaire est indéterminé. Les mêmes
mentions annotées servent de dénominateur partout. La projection historique
compte les substitutions automatiques prévues, les modes ombre ceux dont
l’ancre est renseignée, y compris leurs propositions. Ce ne sont pas des
exports validés. Les modifications hors annotation ne prouvent pas à elles
seules une sur-pseudonymisation : une annotation ciblée n’est jamais exhaustive.
Les plages métier explicitement annotées, lorsqu’il y en a, sont mesurées
séparément.

Le prototype mesure la couverture, **pas** la résolution des identités : deux
homonymes exacts restent indiscernables dans leur graphie produite. Une
bijection entre composants ne reconstitue pas seule une graphie originale
(casse, accents, ponctuation). L’aller-retour mémoire s’appuie donc aussi sur
la valeur exacte par occurrence. Un usage en production exigerait un contrat
compatible avec le dictionnaire, les collisions et la restauration des
réponses libres ; aucun stockage ni migration n’est introduit ici. Les
autres catégories et les gardes de production restent inchangées.

La stratégie conserve le partage de patronyme et de prénom, donc aussi des
indices de fréquence et de lien entre mentions. Elle ne constitue pas une
anonymisation. Conserver les initiales accroîtrait en plus la possibilité
de recoupement ; elles ne sont pas réécrites par défaut. Ne pas conclure
à une réduction de la revue ni à une confidentialité effective sans
qualification sur des documents annotés et des exports réels.

Les clés replient casse, espaces, apostrophes et traits d’union typographiques
sans enlever les accents ni traiter NFC/NFD comme équivalents. Le découpage
admet les formes avec trait d’union, apostrophe ou particule attestée ; il
s’abstient sur une suite de prénoms séparés par des espaces quand la
frontière avec le patronyme n’est pas établie. La recherche globale exige
soit une paire déjà attestée, soit un patronyme attesté avec civilité.
Une mention Personne isolée peut être couverte si son rôle lexical est unique.
Une même graphie attestée dans les deux rôles, un chevauchement non résolu
ou la rencontre d’une autre catégorie détectée font reculer le prototype.

### Premier résultat avec les vrais actifs ONNX

Huit documents publics de développement, 31 mentions Personne annotées,
dont deux avec propriétaire indéterminé :

| Projection | Complète | Partielle | Absente |
| --- | ---: | ---: | ---: |
| Historique | 26 | 0 | 5 |
| Ombre stricte | 9 | 0 | 22 |
| Ombre incrémentale | 28 | 0 | 3 |
| Lexicale | 25 | 0 | 6 |

La projection lexicale couvre deux patronymes que l’historique laisse en
revue, mais que l’ombre incrémentale couvre déjà. Elle perd trois mentions
dans le cas des prénoms multiples. Aucun des 44 remplacements de composants
ne se situe hors d'une plage Personne détectée sur ce petit lot : la
recherche globale n'y rattrape donc pas de détection manquée. Les 8
allers-retours lexicaux du TXT sont exacts en mémoire. Aucun remplacement
en dehors des mentions annotées, mais aucun fragment métier négatif
annoté sur ce lot : pas d’estimation fiable de la précision en pratique.
L'oracle de mentions exactes couvre 28/31 en lexical contre 27/31 en
historique et 29/31 en incrémental : ne pas confondre ce contrôle de
segmentation avec le résultat ONNX.

Ne pas remplacer le moteur historique par ce prototype. Le prochain test
utile est le même comparatif sur les 3 à 5 identités annotées localement,
en gardant séparés le masquage d'un composant et l'identité à laquelle il
appartient.

### Variante exhaustive : dissocier découverte et recherche

La même commande `--lexical` conserve le résultat conservateur et ajoute
`lexical_exhaustive_experiment`. Les détections Personne servent à découvrir
les composants, jamais à autoriser leur substitution à chaque occurrence.
Le découpage et la clé sont ceux des utilitaires d’identité existants, y
compris les prénoms intermédiaires et la normalisation canonique sans accents.
La recherche relit le texte **original** aux frontières lexicales, quelle que
soit la casse, sans civilité, score individuel, paire attestée ni groupe
d’identité. Les deux dictionnaires et le plan non chevauchant sont
vérifiés en mémoire ; aucune substitution expérimentale n’est exportée.

Les chevauchements de composants sont départagés de façon déterministe ;
une même plage n’est jamais remplacée deux fois. Une graphie présente dans
les deux dictionnaires est remplacée selon le rôle de l’ancre exacte quand
il est connu ; sinon le patronyme est prioritaire et ce choix est compté comme
ambigu. Les collisions avec les autres catégories détectées **sont
comptées**, pas filtrées dans cette expérience brute. En production, les
catégories et leurs gardes ne changent pas.

Le runner existant ajoute trois petits contrôles annotés, **séparés** des
huit cas publics. En mode oracle, seule la première mention complète est
injectée : les autres mentions sont des absences provoquées, pas des
erreurs attribuables à GLiNER. En vrai ONNX, on mesure séparément les
occurrences sans recouvrement par une proposition d’origine modèle **à
l’entrée de l’arbitrage** et les occurrences sans détection Personne finale.
L’absence de proposition à cette étape ne renseigne pas les scores bruts
sous seuil. Les annotations couvrent les rôles des composants et les
homographes métier attendus ; les composants supplémentaires hors
annotation ne sont pas assimilés automatiquement à des faux positifs.

**Résultats avec GLiNER ONNX et ses actifs épinglés.** La couverture compte
les mentions entièrement couvertes sur une projection ; aucune couverture
partielle sur ces deux lots.

| Projection | 8 cas publics (31 mentions) | 3 contrôles (9 mentions) | Faux positifs sur 4 négatifs des contrôles |
| --- | ---: | ---: | ---: |
| Historique | 26 | 3 | 0 |
| Ombre stricte | 9 | 3 | 0 |
| Ombre incrémentale | 28 | 3 | 0 |
| Lexicale conservatrice | 25 | 2 | 0 |
| Lexicale exhaustive | 31 | 9 | 3 |

- **Découverte :** 10/10 clés prénom et 9/9 patronyme dans les huit cas ;
  4/4 et 3/3 dans les contrôles. Les rôles de référence sont annotés
  indépendamment ; nombres de clés par document additionnés.
- **Récupération :** sur les huit cas, 9/9 mentions sans proposition
  Personne d’origine modèle à l’entrée de l’arbitrage sont couvertes, dont
  3/3 sans détection Personne finale. Sur les contrôles, 6/6 mentions isolées
  sans détection finale sont couvertes. Le cas à prénoms multiples passe de
  0/3 à 3/3 par rapport au lexical conservateur.
- **Erreurs :** zéro résidu sur les mentions annotées des deux lots. Les huit
  cas publics n’ont pas de négatifs annotés ; zéro édition hors annotation.
  Les trois témoins de collision sont le mot de couleur « rose », le nom
  commun « marchand » et un titre d’œuvre contenant « Lucie ». Les trois
  éditions touchent aussi une plage classée dans une autre catégorie par le
  moteur ONNX. La frontière protège le code « verron2 ». Avec la seule
  première mention injectée par contrôle, le résultat reste 6/6 récupérations
  et 3/4 négatifs touchés, sans utiliser les prédictions de GLiNER.
- **Cohérence et restauration :** une valeur par clé et par dictionnaire,
  espaces de marqueurs distincts et restauration exacte en mémoire sur
  11/11 textes. Ni sortie réelle ni garantie de restauration d’une réponse
  libre. Cela justifie de mesurer la recherche exhaustive sur des annotations
  réelles, pas de l’activer telle quelle.

### Dictionnaire unique : alias et propagation sont deux décisions

Le même diagnostic compare maintenant la variante exhaustive précédente à
`lexical_exhaustive_experiment.unified`. Le plan exhaustif global est conservé
à l'identique. La nouvelle politique n'ajoute que des composants isolés
ancrés sur une plage que le détecteur a classée Personne ; une civilité
éventuelle reste en clair. Un composant découvert ainsi ne devient **pas**
une clé autorisée pour une recherche globale. Aucun filtre de vocabulaire
et aucune modification du moteur ne sont introduits dans cette expérience.

Chaque clé normalisée produit un seul marqueur lexical, même si les indices
de rôle sont contradictoires ou absents. Ces indices restent des métadonnées,
ni une décision d'identité ni un préalable au masquage. L'alias commun ne
prouve pas que deux personnes sont identiques. Il ne rend pas à lui seul
réversible une réponse libre : le test octet pour octet utilise le relevé
des graphies originales par position. Aucun dictionnaire n'est persisté.

Le runner et les trois contrôles publics vérifient que l'unification ne retire
aucun intervalle global, n'en introduit aucun nouveau et que les tests
d'homographes gardent leur portée : fusionner les marqueurs n'est pas
corriger les faux positifs de la propagation. Les nouvelles substitutions
exactes sont comptées séparément des marqueurs coalescés.

### Campagne d'ablation du dictionnaire unique

Révision de V0 : `f6d1f18f4666dd84a9ea3483d9fce2bbb21b7dc5`.
La référence historique est le chemin effectif de cette même révision ;
l'exhaustif à deux espaces d'alias et V0 relisent la même détection. Le
binaire est indépendant de l'application. Aucun plan lexical n'est exporté.

- V1 : une plage d'apprentissage doit être couverte par **un** candidat
  Personne admis de source modèle ou règle. Ni la réunion de plusieurs plages
  adjacentes, ni le rattachement/propagation déjà effectué ne constituent
  une source indépendante.
- V2 : une plage que le parseur décompose doit garder une structure de nom
  plausible, même si sa plage entière a été admise. Cette ablation
  n'applique pas le filtre de provenance de V1.
- V3 : une proposition lexicale tardive ne peut pas écraser, ni scinder,
  une plage non-Personne présente dans le plan de référence. Les clés
  apprises ne sont pas modifiées par ce contrôle.
- V4 : combinaison **explicite** des garde-fous qualifiés, pas d'activation
  implicite des trois. Les emplacements exacts restants sont évalués
  sur le même lot avant de choisir la combinaison.

```bash
# Même commande locale avec les actifs épinglés ; --out doit être neuf.
./scripts/run-m73-identity-diagnostic.sh --txt "$TXT" --models "$MODELS" \
  --ort "$ORT" --shadow --lexical --ablation-full --gold "$GOLD" --out "$OUT"
python3 benchmarks/m7/identity-diagnostic/shadow_public.py "$DIAGNOSTIC" \
  --models "$MODELS" --ort "$ORT" --lexical --ablation-full
# Grand lot exactement épinglé, première passe avec seulement historique/exhaustif/V0.
"$DIAGNOSTIC" --ablation-corpus "$M7_PUBLIC_3143" --models "$MODELS" \
  --ort "$ORT" --out "$PUBLIC_OUT"
# Les ablations sont disponibles après qualification locale, et V4 si justifiée :
# ajouter --ablation-full [--v4-mask v2,v3] à la commande du corpus.
```

Le corpus est exact si son SHA-256 est `b39943b9630b5c0518bfbfa2076959809cd293c671bf6ddfa33f858617dd966f`
et l'ensemble de ses identifiants est vérifié. Le lot contient 443 textes
Gretel, 300 FR-PII-Bench et 2 400 OpenPII-FR. Les ressources et versions de
GLiNER et ONNX Runtime sont celles de la campagne M7 existante.

Le rapport compare en mémoire chaque intervalle annoté, puis ne sort que
les compteurs appariés par catégorie et corpus. La précision exacte est
celle des **intervalles** émis par rapport aux annotations ; découper un
nom en composants peut perdre des correspondances exactes sans diminuer le
masquage des lettres. Une prédiction sans équivalent exact n'est pas
nécessairement un faux positif sémantique. Les plages explicitement
protégées sont comptées séparément. Les résidus critiques **de projection**
ne constituent pas des fuites dans un export. Les restaurations lexicales
sont vérifiées sur le texte en mémoire ; l'historique ne restaure que les
vrais exports produits après ses gardes. La revue de production n'est pas
court-circuitée. Le pic mémoire est commun au processus ; les coûts de
projection par mode excluent la détection ONNX partagée. Les plans et
références d'un document réel restent dans un dossier privé hors dépôt.

Pour le premier rejeu complet de la PR #37, V4 combine V2 et V3 : la
première réduit des faux positifs de propagation dans la qualification
locale, la seconde protège les catégories déjà présentes. V1 n'ajoute pas
de gain mesuré à ce stade. Ce choix est comparatif, pas une recommandation
d'activation. Sur les huit cas publics avec ONNX, V0 à V4 couvrent 31/31
mentions annotées ; sur trois témoins synthétiques complémentaires,
V3 et V4 couvrent 6/9 plages typées Personne, contre 9/9 pour V0 à V2.
Cela ne démontre pas une fuite en sortie, mais constitue une régression
de couverture typée à surveiller. Les trois faux positifs annotés des
témoins sont inchangés.

### Dépendances du moteur historique et protocole d’isolation

Le comparateur stable est `f6d1f18f4666dd84a9ea3483d9fce2bbb21b7dc5`.
Un écart avec ce comparateur n’attribue pas à lui seul un gain ou une perte
à un étage du moteur. La chaîne réelle suit cet ordre :

| Étage | Entrées et dépendances | Effets à distinguer |
| --- | --- | --- |
| [`resolve_seeds`](../../crates/anonym-core/src/txt/detection.rs) | Candidats modèle/règles admis ; les conflits avec une revue existante ont déjà été retirés. Priorités, bornes, répétitions indépendantes et indices de civilité/forme légale peuvent régler les inclusions entre plages. | Produit les graines. Modifier cette sélection change les ancres de tous les étages suivants, pas uniquement une plage détectée. |
| [`propagate`](../../crates/anonym-core/src/txt/detection.rs) | Graines, texte original, plages protégées, historique facultatif. Détermine des propriétaires, rapproche les graphies et propage selon les indices et conflits ; une forme faible peut empêcher un rattachement sans pouvoir l’établir. | Produit entités, revues d’alias et propositions d’association. Filtrer les revues concurrentes et soustraire leur chevauchement aux entités modifie également le contexte donné à l’étage suivant. |
| [`name_recovery::recover`](../../crates/anonym-core/src/txt/name_recovery.rs) | Texte, entités et revues déjà consolidées, protections et relecture locale GLiNER bornée. | Ajoute des candidats **en revue**, avec des propriétaires possibles quand la preuve le permet. Ne produit ni substitution automatique ni dictionnaire. Retirer un rattachement amont peut changer les fenêtres et la consommation du budget de relecture. |
| [`resolve_export_review`](../../crates/anonym-core/src/txt/export_guard.rs) | Rapport préparé, rapport connu, texte et empreintes compatibles, une décision par revue ; retrouve aussi les identifiants critiques selon les règles. | Résout les décisions et vérifie la couverture avant réécriture ; une décision automatique sur une identité incertaine peut masquer sans rattacher. Les gardes, la vérification d’intégrité et la restauration restent obligatoires. |

Ainsi, les contributions des quatre étages ne sont ni indépendantes ni
additives. La couverture d’une plage Personne, la décision de la masquer et
son propriétaire sont trois observations différentes. En particulier, une
mention masquée sous une autre catégorie n’est pas comptée comme Personne ;
une revue obligatoire sans fichier produit n’est pas une fuite exportée,
mais ne doit pas non plus être comptée comme un export propre.

**Protocole ultérieur, seulement sur demande.** Il ne crée ni variante
supplémentaire, ni nouvelle règle d’apprentissage de composants. Geler
d’abord les sorties intermédiaires de la référence et les annotations
avant d’inspecter les erreurs. Épingler textes, version, modèle/tokenizer,
runtime, conditions et politique de décision. En diagnostic hors
production, comparer observation par observation de part et d’autre
des quatre frontières ci-dessus, avec des dénominateurs appariés. Si une
isolation devient nécessaire, figer les entrées d’un étage et son protocole
de mesure ; ne réexécuter la chaîne aval que dans un second essai explicite,
afin de séparer l’effet local des conséquences cumulées. Signaler les
changements de fenêtre, de provenance, de catégorie, de revue et
d’association, et attribuer le premier écart prouvé seulement. Ne jamais
désactiver `resolve_export_review` pour fabriquer un export comparable :
au besoin, faire une comparaison contrefactuelle de plans en mémoire,
étiquetée comme telle, distincte des vrais exports.

Les mesures de rappel/précision exacts, les faux positifs contextualisés,
les mentions non tranchées, les décisions imposées et la restauration
exacte ont des dénominateurs distincts. Aucune extrapolation du lot public
et aucune conclusion finale sur V5 avant le résultat de la CI appariée ;
la branche expérimentale ne recommande pas un remplacement de
l’historique. Hors corpus public/synthétique, les traces détaillées,
correspondances et extraits restent hors GitHub.

### V5 : conserver les masques historiques sans réapprendre une clé

V5 part des mêmes substitutions V0 que `f6d1f18`, sans activer V1–V4.
Elle ne change ni les racines ni la propagation. Dans la projection, une
Personne automatique insuffisamment couverte peut reprendre sa plage
historique entière. Les petits fragments inclus sont alors remplacés par
cette plage ; un chevauchement traversant ou une revue concurrente n'est
ni scindé ni fusionné. Les autres catégories gardent leurs plages.
Le registre en mémoire sépare les marqueurs des composants et les masques
entiers ; il vérifie la cohérence par clé dans chaque famille de masques
et l'inversion exacte, sans prétendre résoudre l'identité entre les deux.

`--ablation-full --v4-mask v2,v3 --v5` active la projection V5 et une
qualification TXT supplémentaire, uniquement sur le corpus public
épinglé, plus deux témoins synthétiques. L'adaptateur expérimental ne
transforme jamais une proposition lexicale en autorisation : si elle
n'est pas déjà couverte et ne heurte ni les autres catégories ni les
protections, elle arrive en revue obligatoire. Les trois branches
repartent de la même inspection et du même dictionnaire initial ; elles
emploient la préparation de revue, la garde d'export et la réécriture
réelles. Aucune décision ne leur est fournie. Seules les sorties valides
sont écrites à neuf, relues et restaurées avec le dictionnaire producteur
réinstancié. Les TXT témoins sont supprimés sans être archivés.
Ce banc ne teste pas le service de publication Windows, SQLite ou DPAPI.

Les comptes historiques M7 sur rapport brut et ceux de la qualification
TXT avec revue préparée sont deux références distinctes. Les cohortes
des 191 pertes et du gain unique sont évaluées en projection puis sur les
plages de remplacement émises ; une revue bloquée n'est pas un succès.
Le banc ne prétend pas produire automatiquement chaque masque lexical.
Le compteur critique du nouveau banc TXT inclut également téléphone,
e-mail, carte d'identité et plaque, suivant le périmètre de la garde
d'export. Le compteur de la campagne précédente n'est pas réinterprété.
