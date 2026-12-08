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
