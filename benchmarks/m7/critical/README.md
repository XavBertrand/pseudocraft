# M7.1 — qualification indépendante des identifiants directs

Référence moteur figée : master `6cbc253dd1a7666a7221cceda1f58b75e4b96624` (fusion M7.0).
Corpus conçu et annoté avant toute modification des règles ou lecture des échecs individuels.
Les textes, contextes et valeurs n'ont pas été tirés des corpus M7.0 ni de documents réels.
Aucun texte, contexte, résultat individuel ou seuil de ce lot ne doit servir à ajuster une règle ;
écrire des fixtures de développement distinctes pendant l'implémentation.

49 textes : 7 textes par catégorie (NIR, permis, CNI, passeport, carte bancaire), 2 textes
mixtes, 12 contrôles sans données sensibles annotées. 39 mentions et 59 contrôles de conservation
(attention : les données non annotées ne sont pas déclarées protégées). Les NIR utilisent
des matricules synthétiques non attribuables (ordre 000), avec clés calculées, volontairement
incorrectes ou absentes ; ils testent la structure et non la validité administrative. Les cartes
emploient des numéros de test connus ou des variantes synthétiques. Les autres numéros
sont des chaînes factices, non issues de pièces d'identité.

Le banc M7.0 ne connaît pas la catégorie CNI : la projection commune code ces
annotations `case_id` et les isole par sous-corpus. La confidentialité de ces mentions
est évaluée indépendamment de la catégorie de prédiction. Ne pas interpréter le
score exact typé de ces annotations comme une mesure de classification CNI.

Vérifier `(cd benchmarks/m7/critical && sha256sum --strict -c holdout.sha256)`.
Utiliser `m7_qualification -- run full benchmarks/m7/critical/holdout.json MODEL ORT OUT.json OUT.md`
sur la référence et sur le candidat, puis `m7_qualification -- compare` avec leurs rapports.
Mesurer les exports propres parmi exports et tentatives, les résidus par catégorie,
les revues obligatoires, les gardes, les erreurs, les restaurations exactes et les
contrôles métier. Un lot synthétique de cette taille ne permet pas de garantir
l'absence de fuite sur des documents réels.
