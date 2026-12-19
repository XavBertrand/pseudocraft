# PseudoCraft S2 : propositions d'identité expérimentales (PR57)

Référence B1 : `0ffd0511464133e0e5d624ef0c43ecaac0d62c23`. Aucun changement de politique.

## R1 : limite d'identifiabilité

Une répétition exacte de nom complet n'est pas une preuve d'identité, avec ou sans
civilité. Transformer l'absence de contradiction en preuve positive fusionnerait les
homonymes là où le contexte accessible ne désambiguïse pas. Conserver cette classe en
revue et distinguer l'absence de civilité du manque de preuve. Sur un prochain banc,
une preuve explicite (p. ex. deux mentions associées sans ambiguïté au même identifiant
déterministe et qualifié) est à évaluer séparément ; le nom répété est une clé de
recherche, pas l'autorité de regroupement.

## R3 : séparer blocage géométrique et contradiction

Le témoin R3 isole une seule occurrence dont le titre inclus a été retiré par
l'adaptateur ; elle empêche aussi l'autre occurrence, dont la géométrie native est
exacte, d'être promue. Cela ne justifie pas de retirer aveuglément un membre inéligible :
les civilités contradictoires, les conséquences de la coordination, les identités
historiques concurrentes et les plages mixtes restent des vetos. Pour R3, éprouver
d'abord une partition en sous-ensembles de plages disjointes dans laquelle le membre
non retenu reste en revue et conserve intégralement ses contraintes d'export. Le
témoin n'autorise aucun export ni transfert implicite de propriétaire.

## Propositions d'organisations et de noms courts

- Organisations : `organization_name`, `organization_spelling` et formes juridiques
  fournissent des candidats sur des plages déjà détectées. Exclure les formes
  contradictoires, les racines communes et les sociétés apparentées. Pour établir une
  relation, il faudrait mesurer un lien explicite avec le même identifiant qualifié
  ou une équivalence déclarée sans concurrent ; ne pas réutiliser le seuil de
  confiance de l'ancien chemin sur les scores NeMo.
- Noms courts : tester des propositions (pas des fusions) avec un seul propriétaire
  fort compatible dans le contexte local. Vérifier initiales, particules, homonymes,
  noms de fonction, civilités et revendications historiques avant de proposer.
- Toute adaptation : prévalence des preuves, précision des liens, abstentions, pertes
  critiques, faux regroupements et restauration exacte mesurés avant activation.

## Garde de validation R2

L'incertitude d'identité ne doit pas être compensée par l'amélioration du
bornage. L'essai de rejeu R2 est limité aux singletons du groupe de graphies ;
la correction d'une civilité incluse ne doit pas élargir une cohorte à plusieurs
mentions. Le test homonymes de même civilité, non adjacents, exige deux revues.
Les éventuelles mesures d'un essai antérieur non borné ne qualifient pas celui-ci.

## R3 : contrat à éprouver, non activé

Isoler une géométrie locale ne peut vouloir dire effacer le membre comme preuve.
Conserver sa plage, sa décision obligatoire et tout mandat indépendant. Une
partition ne peut aider qu'en présence d'une preuve positive qui identifie les
membres retenus indépendamment du membre mis à l'écart, sans réutiliser sa
civilité, son score ou son rattachement. Toute coordination distincte, civilité
incompatible, contradiction de propriétaire, chevauchement de protection et
preuve homonymique demeure veto. Sans une provenance suffisante à établir ce
contrat, maintenir la revue : le témoin actuel prouve le mécanisme de veto, pas
la sûreté de son retrait ni un gain de gestes.

## Contrats de propositions et garde-fous de décision

| Phase | Témoin positif requis | Contre-témoins / échecs non compensables |
|---|---|---|
| R5 organisation | Même identifiant qualifié et explicitement rattaché à deux plages déjà détectées, avec catégorie et formes juridiques compatibles : proposition, non rattachement automatique. | Racine seule, entités liées mais distinctes, identifiant absent/contesté ou rattaché à une autre section, formes contradictoires. |
| R6 nom court | Plage déjà détectée ; ancre de personne corroborée et unique dans un contexte où le rapprochement est attesté ; proposition nominative explicite. | Initiales/patronymes partagés, contexte contradictoire, simple proximité, translittération sans autre preuve, homonyme historique. |
| R7 action groupée | Liste explicite des plages et des preuves ; revalidation complète par Rust au clic et à l'export, transaction atomique ; audit par occurrence. | Un seul membre inéligible ou référence périmée annule l'action ; séparation/annulation remettent exactement les états ; réouverture ne change pas les octets restaurés. |
| R8 protection neutre | Sensibilité certaine indépendamment de l'identité, bornage complet, réversibilité démontrée ; décider de la cohérence narrative séparément. | Aucune automaticité implicite d'export ; ne pas substituer un masque neutre à un mandat, à une identité déjà confirmée ou à une plage mixte ; pas de perte de protection, de collision, ni d'inférence de propriétaire. |

Utiliser d'abord des observations injectées et des contre-témoins après
redémarrage. Compter la couverture, les propositions, les décisions
obligatoires et les gestes séparément.
