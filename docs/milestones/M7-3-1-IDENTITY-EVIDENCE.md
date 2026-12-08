# M7.3.1 · Observer les preuves jusqu’au plan de revue

**Instrumentation uniquement**, depuis `develop` après la #35.
Le résolveur, les décisions de revue, la validation, la réécriture,
l’export et la restauration n’emploient aucune donnée produite par ce
diagnostic. Aucun nouveau modèle, aucune nouvelle dépendance, aucun
changement de schéma SQLite ou de stockage DPAPI. Le mode ombre et
toute modification d’attribution restent hors de cette PR.

## Ce qui est conservé

Le [diagnostic local M7.3](M7-3-LOCAL-DIAGNOSTIC.md) capture un journal
séparé derrière `identity-diagnostics`, avec des jointures exactes
**(intervalle UTF-8, catégorie, ordinal de propriétaire)**. Les
ordinaux ne sont ni les numéros du plan historique, ni des identités
persistantes ; ils n’ont de sens que dans la capture en cours.

| Étape interne | Information observée | Ce que cela ne signifie pas |
| --- | --- | --- |
| Propagation, avant sélection du candidat | Source de la revendication (document, historique, revue), forme, présence d’une ancre forte, résultat du filtre de contexte, civilité concordante ou contradictoire si connue | Un filtre franchi n’est pas à lui seul une preuve ni un feu vert |
| Propagation, branches déjà utilisées | Proposition de lien du moteur actuel, ou révocation avec passage en revue | Une proposition n’est pas un export ni une autorisation nouvelle |
| Élargissement des revendications | L’ancien moteur a réintroduit ce propriétaire par un motif lexical au moment de construire les revendications | Il n’existe pas forcément un pseudonyme disponible ni un candidat présentable |
| Plan de revue effectivement construit | Base de pseudonyme introuvable, séparation explicite, conflit d’affectation ou compatibilité technique | Le booléen `compatible` ne mesure pas la plausibilité dans cette phrase |

Seuls les propriétaires de catégorie personne ou organisation sont
corrélés dans cette première étape. Les exclusions avant l’évaluation
locale (plage protégée, limites, chevauchement), les branches sans
évaluation contextualisée et la récupération indépendante ne deviennent
pas artificiellement des preuves négatives. Une graphie sans résultat
observé est comptée séparément. Les raisons détaillent les prédicats
existants, sans inventer d’explication pour les traits absents.

## Lire les résultats

Recompiler le binaire de développement et reprendre la commande de
[M7.3](M7-3-LOCAL-DIAGNOSTIC.md). Pas de nouveau paramètre ni d’appel
d’inférence supplémentaire pour produire les traces.

- **`identity-aggregate.json`** : sous `identity_evidence`, uniquement
  la couverture et des comptes/valeurs booléennes. On compte les
  combinaisons **occurrence, catégorie et propriétaire** remplissant
  toutes ces conditions : revendication par graphie, candidat effectivement
  proposé, aucune forme locale ayant franchi le filtre et aucune
  proposition de lien observée. La sous-mesure `..._as_compatible`
  indique l’intersection avec les candidats techniquement compatibles,
  pas avec une autorisation automatique.
- **`identity-private.json`**, avec `--private-report` : les faits
  codés sont dans `trace.identity_evidence.events` et les candidats
  réunissant ces conditions dans `locally_rejected_review_candidates`.
  Ces fichiers, comme le texte et les rapports détaillés habituels,
  restent sur la machine. Pas de noms, valeurs, empreintes réutilisables
  ou chemins ajoutés à l’agrégat.
- Plafond indépendant de **12 000 observations**. `--focus` ne modifie
  que la trace des scores GLiNER. Si le plafond d’observations est
  dépassé, `truncated` vaut vrai et les compteurs d’intersection et la
  liste privée deviennent `null` : une absence dans la trace n’est pas
  une preuve d’absence ni une baisse des conflits. Les décisions
  effectives ne changent pas en cas de plafond.

Le croisement signale qu’un propriétaire écarté localement est revenu
par graphie **et** figure dans le plan ; il ne dit pas que cette graphie
est l’unique source de sa candidature (le dictionnaire peut aussi le
fournir), ni que le plan refuse ou autorise un futur lien automatique.

## Limites du dictionnaire actuel avec les homonymes

Dans `txt/pseudonyms.rs`, l’affectation automatique stabilise un
pseudonyme par catégorie, forme stable et propriétaire canonique. Une
chaîne et son propriétaire canonique ne sont pas un identifiant
d’occurrence. Deux homonymes non distingués peuvent donc être fusionnés
alors même que la restauration UTF-8 est exacte. Le score de restauration
ne valide pas la vérité des rattachements.

Une séparation explicite en revue (`txt/review.rs`) crée un propriétaire
lié à la révision/l’intervalle. Les affectations revues ont leur clé
de reconstruction exacte par propriétaire (`txt/pseudonyms/review_assignments.rs`).
Deux occurrences de même graphie peuvent ainsi avoir deux remplacements
réversibles. Ces séparations et les masques neutres ne constituent
toutefois pas des identités réutilisables automatiquement dans d’autres
documents. Les instantanés existants gardent les affectations et les
clés nécessaires à la restauration ; ils ne décrivent pas un graphe
persistant de personnes. Toute évolution future devra d’abord prouver si
la séparation existante suffit ; aucune migration préventive.

## Vérification

Les tests synthétiques utilisent un patronyme partagé avec deux
civilités distinctes : vérification de la présence du contre-indice,
de son arrivée au plan, et de l’égalité du rapport et du plan avant/après
activation de la capture. Les tests isolent une forme admissible
du même propriétaire, des intervalles distincts, le plafond et la
confidentialité du rapport partageable. Les 8 témoins publics existants
sont conservés ; le lot indépendant de 16 cas reste hors Git et hors
ajustement des règles. Ce jalon n’étend ni le corpus ni les seuils.

Sur le témoin public `05-shared-surname` (oracle), le plan conserve ses
trois décisions. Parmi **six** couples occurrence–propriétaire proposés
après une revendication par graphie, **quatre** avaient été écartés
localement puis marqués techniquement compatibles. Ce sont des options
de revue, pas quatre décisions erronées prouvées. Les huit témoins oracle
publics conservent leurs totaux de revue et de statuts de mentions.
