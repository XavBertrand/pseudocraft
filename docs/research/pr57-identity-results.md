# PseudoCraft · identités N0/S2 · résultats intermédiaires

Sur les six ACC V2 publics, B0 `ff0e9c0` et B1 `0ffd051` ont les mêmes décisions
et les mêmes sorties, à capture et scoreur égaux : 733 lignes obligatoires, 45
substitutions planifiées, zéro candidat de rattachement disponible. ACC-05 est le seul
export et il restaure exactement. Ce diagnostic ne qualifie pas le traitement des
documents longs en usage réel.

- Ambiguïtés d'identité 588, motifs identifiant 145. 130 lignes légitimes à conserver
  selon l'oracle sont toutes dans les 145, **pas** dans les 588.
- Sur 494 mentions Personne présentées au résolveur B1 : sans civilité compatible
  230 (229 seul), veto du groupe causé par un membre inéligible 118 (114 seul),
  nom complet non parsable 114, sans géométrie native exacte 3, graphie/bornes
  invalides 1. Les motifs se recouvrent ; seuls 33 n'ont aucun veto primaire.
- Les signaux natifs supprimés sont observés sur 48 des 494 plages Personne.
  Les arêtes comprennent 34 `person_name` exactes et 14 imbriquées ; les autres
  labels imbriqués (5 organisations, 3 villes, 2 entreprises) peuvent être des
  concurrents, pas des preuves positives. Aucune paire imbriquée first_name/last_name.
  Les scores du même modèle ne sont pas indépendants.
- La civilité expérimentale large retire 117 lignes, 112 sur ACC-02 seul, sans gain
  d'export et sans moyen de garantir l'absence d'homonymes distants. La version
  prudente singleton confirme la réversibilité sur témoins mais retire 0 ligne sur
  ACC V2. Le prototype d'alias d'organisation explicite passe ses tests, mais la
  construction nécessaire n'existe dans aucun des six témoins. Aucun candidat
  qualifié n'a réduit la charge sur ACC ; ne pas déduire un optimum intrinsèque de N0.
- Les 464 rapprochements excédentaires se décomposent en 32 déjà automatiques et
  432 pending ; 309 mêmes graphies et 123 variants par rapport au représentant.
  Pour 24 pending, le Gold reconnaît une ancre automatique pure ; aucune proposition
  B1 n'expose ce rattachement. Les 408 autres n'ont pas cette ancre. Le maximum O5
  substitue 77 interventions de groupe à 508 lignes sûres avec connaissance
  parfaite du titulaire : 302 actions restantes (225 hors champ +77).
  Il n'autorise aucun export bloqué et n'est pas une mesure de gestes.

## Diagnostic par couche

| Question | Ce qui est démontré | Ce qui n'est pas établi |
|---|---|---|
| Minimum fiable avec N0 | 733 lignes dans les bras qualifiés sur ces six dossiers. | Minimum atteignable sur les dossiers longs et gestes/temps réels. |
| Part de l'oracle récupérée | 0/431 actions supplémentaires démontrées par les mécanismes prudents sur ACC. | Part récupérable avec preuve documentaire ou confirmation cohérente en DEV. |
| Limitations Rust | Différence de civilité incluse/externe, veto de groupe, aucun candidat présent dans ce rejeu, transformation des 130 observations en revue identifiant. | Une preuve générique de co-identité ou de non-sensibilité pour les occurrences restantes. |
| Besoin d'un autre modèle | 575 exactes nominales projetées contre 541 exactes en entités archivées ; une part est perdue après projection. Sur 675 mentions certaines : 46 chevauchements compatibles non exacts et 54 sans chevauchement de catégorie compatible dès la projection. | Ces 54 ne sont pas nécessairement absentes du flux brut ; C11 n'est pas qualifié et ne résout pas la co-référence. |

Les 130 zones sont scoreur-positives pour la **préservation**, pas une règle de
mise en clair. Les motifs les plus importants sont 82 `sensitive_account_id`,
23 `state` et 11 `postcode`, tous native fallback. Le filtre monétaire n'est
pas en cause : aucune de ces plages ne recoupe même un montant déjà préservé.

## O1–O5 : actions restantes, une confirmation par groupe

| Dossier | B1 lignes | O1 exact | O2 typographique | O3 structure | O4 titulaire oracle | O5 accounting |
|---|---:|---:|---:|---:|---:|---:|
| ACC-01 | 208 | 120 | 120 | 113 | 101 | 101 |
| ACC-02 | 360 | 151 | 151 | 142 | 118 | 118 |
| ACC-03 | 147 | 84 | 84 | 77 | 67 | 67 |
| ACC-04 | 5 | 5 | 5 | 5 | 5 | 5 |
| ACC-05 | 7 | 6 | 6 | 6 | 6 | 6 |
| ACC-06 | 6 | 5 | 5 | 5 | 5 | 5 |
| **Total** | **733** | **371** | **371** | **348** | **302** | **302** |

O1/O2/O3 utilisent des veto obtenus avec le Gold ; ils ne sont pas implémentables
par comparaison de chaînes seule. O4 connaît les titulaires et O5 applique
le même idéal au coût d'une action de groupe, en gardant les 225 lignes hors
périmètre. Ils coïncident ici sous ces hypothèses. Les paires et les actions
groupées ne sont pas des décisions Rust retirées ni des clics réels.
Aucun résultat n'ouvre un export bloqué.

Dans le groupe de préservation explicite (130), l'étiquetage descriptif des
gabarits publics donne 89 références de pièce ou de procédure, 34 codes de
département (explicitement formulés comme tels) et 7 non classés. Privilégier
une preuve positive de provenance documentaire indépendante de la valeur,
puis tester avec des références ayant même forme mais réellement personnelles
et des codes inclus dans une plage sensible. Ne jamais exclure un code ou une
référence simplement à cause de sa forme.

Sources : [comparaison B0/B1](https://github.com/XavBertrand/pseudocraft/actions/runs/50470039345),
[preuves native/préservation](https://github.com/XavBertrand/pseudocraft/actions/runs/50470915413),
[oracle par niveau](https://github.com/XavBertrand/pseudocraft/actions/runs/50471310842),
[civilité large](https://github.com/XavBertrand/pseudocraft/actions/runs/50470499787),
[civilité singleton](https://github.com/XavBertrand/pseudocraft/actions/runs/50470597077),
[alias d'organisation](https://github.com/XavBertrand/pseudocraft/actions/runs/50470918432).
