# PR #57 — Regroupement de décisions avec preuve (R7 de recherche)

Base d'analyse : B1 `0ffd0511464133e0e5d624ef0c43ecaac0d62c23`. Aucun changement d'interface, de moteur, de politique ou d'autorisation d'export.

## Résultat : pas de groupe autorisé par les preuves actuelles

- `PersonCues` recueille des civilités, la présence de titres médicaux et leur proximité. Ni un titre, ni une concordance de titres, ni une proximité n'identifie une personne.
- Le mécanisme historique `school_person_role` rattache un champ à un type de rôle (élève/professeur). Il ne relie pas deux fiches portant le même rôle à un même titulaire ni à un même identifiant stable. Le rôle n'est pas une relation d'égalité.
- `AliasLists::find/entry` localise une liste sous une formulation introductrice générique et renvoie un index de bloc. Il ne prouve ni le titulaire du bloc, ni la résolution d'une éventuelle contradiction entre des membres. Le chemin historique peut l'utiliser pour chercher des candidats ; ne pas exploiter cet index comme preuve de co-identité des plages S2.
- Les règles d'identifiants (p. ex. matricule) produisent des plages sensibles, pas une relation authentifiée entre deux occurrences nominatives et l'identifiant. Associer un nom à l'identifiant le plus proche serait une nouvelle hypothèse, non une preuve existante.
- Les données d'observation native (y compris les plages imbriquées) renseignent la nature et les bornes, pas l'identité civile. Deux scores ou formes concordants n'apportent pas deux preuves indépendantes.

Sur les six textes ACC V2 publics reproduits en mémoire, le manifeste produit correspond octet pour octet au manifeste canonique. Le balayage des préfixes des champs de rôle scolaire et des intitulés de listes d'alias ne retrouve aucun de ces deux témoins (0 dans chaque dossier). Cette mesure est un filtre de syntaxe reproductible, pas un oracle de toutes les preuves possibles. En particulier, aucun gain de clics ou d'acceptation n'est mesuré.

## Contrat d'un futur candidat, sans modification de politique

Le banc devra recevoir une **preuve de portée**, par exemple une liaison explicite de chacun des champs nominatifs à une même clé d'enregistrement vérifiée individuellement, dans la même source/version. L'autorité ne peut pas être dérivée de la graphie, du rôle seul, d'une distance ou d'une similarité. La preuve porte sur la relation, pas seulement sur l'existence de la clé. Ce contrat n'implique pas qu'une telle clé existe dans le modèle actuel.

1. Restreindre aux plages déjà détectées comme personnes, pendantes, disjointes, de graphie complète identique octet pour octet. Aucune nouvelle plage, aucun élargissement et aucune fusion transitive.
2. Pour **chaque membre**, vérifier un rattachement direct et indépendant au même ancrage, la même révision documentaire authentifiée, la géométrie, l'applicabilité de la décision, les contradictions de civilité, rôles incompatibles, concurrents et propriétaires historiques. Une relation A↔B et une relation B↔C ne prouvent pas A↔C ; chacun doit être ancré au même fait indépendant. Une occurrence sans preuve reste en revue et ne doit pas servir de pont.
3. Ne rien modifier à la préparation : conserver les décisions obligatoires et leur état. Émettre hors produit un paquet de preuve par membre et des identifiants de portée opaques valides uniquement dans cette génération de revue. Pas de corps de texte, stable hash nominatif ni identifiant personnel en journaux.
4. Si et seulement si l'utilisateur confirme le groupe, Rust revalide **tous** ses membres et l'ancre sous le même digest source, la même version/empreinte du dictionnaire et le même jeton de revue. Exécuter un vecteur de décisions explicites dans un état isolé ; valider export, garde-fous et traçabilité, puis engager atomiquement. Sinon ne rien engager : groupe incomplet, ancre périmée ou contradictoire ne doit jamais provoquer un succès partiel.
5. Le contrat `apply_mapping` existant vérifie digests, catégorie, unicité des plages et ancre présente dans les edits ; il exige que les décisions pendantes aient déjà été résolues et ne vérifie pas cette preuve documentaire. Il ne suffit donc pas seul. Réutiliser la vérification d'export après revalidation du groupe, sans traiter l'identifiant d'une action UI comme autorité.
6. Mesurer séparément le nombre de plages, le nombre de décisions explicites et le geste de confirmation groupée. Deux plages validées par un seul clic ne représentent ni deux décisions supprimées ni deux protections en moins.

## Témoins à exiger avant toute activation

- Positif : deux plages existantes de graphie identique, chacune explicitement et sans concurrent rattachée à l'enregistrement vérifié ; une confirmation résout les deux décisions, conserve les mêmes protections et restitue tous les octets après réouverture.
- Ajouter un homonyme hors preuve : il ne rejoint pas le groupe et reste obligatoire. La présence d'un homonyme local contradictoire doit également faire échouer une preuve ambiguë de portée plutôt que d'élargir la résolution.
- Négatifs : nom et civilité identiques mais deux titulaires, rôle répété et clés différentes, clé identique seulement proche, conflit entre l'en-tête et le corps, A↔B/B↔C, passage mixte, garde indépendante, révision obsolète, occurrence dupliquée ou absente.
- Transaction : injecter l'échec du dernier membre et vérifier qu'aucun edit n'est engagé ; vérifier séparation, annulation et restauration octet pour octet pour les deux révisions distinctes.

Pas de candidat produit dans cet état. Poursuivre la recherche de preuves de liaison explicite sans élargir le titre, la similarité ou la répétition en politique d'identité.
