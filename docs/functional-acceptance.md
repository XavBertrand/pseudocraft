# Acceptation fonctionnelle de PseudoCraft · SynthDoc-FR

## 1. Ce que la qualification passée prouvait, et ce qu'elle ne prouvait pas

**Incident signalé sur le portable #46 :** 616 décisions restantes, 0 substitution active, échec de préparation des remplacements et faux positifs de catégorie Personne, notamment des noms communs, ainsi que des numéros de département. Ce sont des observations de l'utilisateur, pas une reproduction indépendante. Aucun document privé n'a été lu, transféré ni utilisé pour écrire les témoins d'acceptation. Le code confirme que le compteur de décisions additionne les décisions non prises, les rattachements manquants et les décisions attendant une préparation réussie. Le compteur de substitutions, lui, compte les entrées effectivement actives dans la carte préparée. Il ne faut donc déduire ni « 616 personnes détectées », ni « le moteur n'a protégé aucune donnée », ni une cause Rust précise de ces seuls compteurs. Le prochain diagnostic utile serait le type d'erreur du contrat de préparation et l'étape exacte, sans texte ni identifiant réel.

| Périmètre existant | Preuve réelle | Angle mort produit |
|---|---|---|
| Lot DEV + REG de #46 | 26 TXT synthétiques épinglés, robustesse et propositions d'identité sur certains cas. | Seulement 4 807 unités séparées par un espace au **total** ; médiane 182, plage 26–515 ; médiane UTF-8 1 183,5 octets, maximum 3 399. Ce n'est pas un test de charge sur un acte de 20 à 50 pages. |
| Annotations de ce lot | 182 plages sensibles déclarées (134 personnes, 44 organisations, 4 contacts) et 77 plages à préserver (59 métier, 18 non sensibles). Les identités certaines permettent 615 comparaisons de paires ; trois lectures d'identité ambiguës sont exclues de ce score. | Les négatifs et invariants ne sont pas exhaustifs. Une mention non balisée n'est pas forcément un faux positif. Une identité incertaine ne doit pas être forcée pour fabriquer un score. |
| Export DEV + REG sur #46 | 26 revues ouvertes, 3 exports comparables, tous restaurés exactement, 6 plages critiques vérifiées. 23 sorties ne pouvaient pas être évaluées : toutes les décisions de revue n'étaient pas couvertes par l'oracle. Zéro groupe d'identité confirmé dans les trois exports. | Le contrôle exige un ensemble d'exports **non vide**, pas 26/26. La couverture est surtout comparée entre deux jeux de décisions sur le même moteur S2 : une absence de régression relative peut coexister avec une fuite, un blocage ou un surcoût présents dans les deux bras. |
| 8 groupes / 27 options individuelles de #46 | 8 groupes étaient appuyés par les annotations avant confirmation ; la borne théorique est 8 gestes évités. 13 des 27 options individuelles étaient correctes, 1 erronée, 13 non évaluables. | Les suggestions ne sont pas des décisions prises et le test d'export n'a pas observé d'économie. Pas de garde sur l'ampleur de la revue ni de mesure des actions WebView2 nécessaires. |
| Windows réel avec modèles | Le cache vérifie le pack, le profil et l'ouverture native de la revue sur un TXT de 81 octets, puis **annule** cette revue. Un test Rust séparé exporte et restaure un courriel synthétique de 36 octets ; REG-04 reste un verrou critique ciblé indépendant. | Le courriel a aussi une protection déterministe. Aucun de ces passages ne démontre à lui seul un parcours complet de revue chargée avec le pipeline applicatif réel et le frontend sur un document long. |
| Windows WebView2 historique | Les scénarios réels couvrent Tauri, le sélecteur natif, l'OCR, des opérations sur l'identité, l'export et la restauration. | Le parcours historique construit des opérations sur un témoin PDF et une projection synthétique contrôlée. Il ne remplace pas un test de la charge de revue produite naturellement par S2 sur un acte long. |
| Tests React/Vitest | Utiles pour les états de l'interface, le payload des décisions, la confirmation explicite, le retrait et l'annulation. | Le test instancie un backend simulé qui renvoie les états d'import, préparation/approbation, export et restauration choisis par la fixture. Il ne démontre ni l'acceptation des modifications par Rust, ni les protections de l'export, ni les latences du produit. |
| Confidentialité M7 et REG-04 | Les contrôles existants restent nécessaires et indépendants. | Une comparaison M7 de non-régression et un témoin REG-04 ciblé ne sont ni un score absolu de confidentialité sur S2, ni une assurance d'utilisabilité. |

**Références gelées et reproductibilité.** Les mesures de taille recomptent, avec `str.split()`, le TXT UTF-8 produit par [le matérialiseur épinglé DEV + REG](https://github.com/XavBertrand/pseudocraft/blob/6f69bcc4d4b572995e11433fd6a0eb474b0d14f8/scripts/prepare-s2-identity.py#L11-L33). Cette convention ne prétend pas compter des mots linguistiques ou des pages. Voir [le périmètre des annotations historiques](https://github.com/XavBertrand/pseudocraft/blob/1aeb67545bd7e5f0f34f7b537db7d541a3f1343b/benchmarks/legal-fr-synth/README.md#L22-L35), [les décisions non couvertes et la poursuite du test](https://github.com/XavBertrand/pseudocraft/blob/6f69bcc4d4b572995e11433fd6a0eb474b0d14f8/apps/desktop/src-tauri/src/experimental/nemo_s2_identity_test.rs#L430-L455), [le seuil « au moins un export »](https://github.com/XavBertrand/pseudocraft/blob/6f69bcc4d4b572995e11433fd6a0eb474b0d14f8/apps/desktop/src-tauri/src/experimental/nemo_s2_identity_test.rs#L594-L607) et [l'exécution correspondante](https://github.com/XavBertrand/pseudocraft/actions/runs/49092529788/job/151020697021). Pour les autres chemins : [sonde Windows de cache](https://github.com/XavBertrand/pseudocraft/blob/6f69bcc4d4b572995e11433fd6a0eb474b0d14f8/scripts/windows-model-cache-e2e/run.py#L195-L241), [courriel natif](https://github.com/XavBertrand/pseudocraft/blob/1aeb67545bd7e5f0f34f7b537db7d541a3f1343b/apps/desktop/src-tauri/src/experimental/nemo_s2_test.rs#L54-L104), [scénario WebView2/OCR historique](https://github.com/XavBertrand/pseudocraft/blob/1aeb67545bd7e5f0f34f7b537db7d541a3f1343b/scripts/windows-webview-e2e/run.py#L321-L371), [backend injecté aux tests frontend](https://github.com/XavBertrand/pseudocraft/blob/1aeb67545bd7e5f0f34f7b537db7d541a3f1343b/apps/desktop/src/App.experimental.test.tsx#L38-L75), [préparation](https://github.com/XavBertrand/pseudocraft/blob/6f69bcc4d4b572995e11433fd6a0eb474b0d14f8/apps/desktop/src/components/ReviewWorkspace.tsx#L408-L435) et [compteurs](https://github.com/XavBertrand/pseudocraft/blob/6f69bcc4d4b572995e11433fd6a0eb474b0d14f8/apps/desktop/src/components/ReviewWorkspace.tsx#L802-L828).

## 2. Contrat de la nouvelle suite

Les fichiers et leurs annotations sont figés **avant** observation des sorties des quatre configurations. Chaque acte contient tous les positifs du scénario et des invariants métier explicites. Le complément des plages sensibles n'est exploitable comme négatif que dans ce corpus construit pour être exhaustif ; un chevauchement sensible/non sensible n'est jamais transformé en conservation forcée. L'annotation d'une sensibilité certaine et d'une identité ambiguë demande un masque sans identité imposée. L'oracle ne donne aucun nom, offset ou choix d'identité au moteur de détection ; il intervient **après** préparation pour noter les sorties et produire les choix synthétiques permis par la revue réelle. La revue ne doit pas ajouter manuellement les détections omises pour rendre le résultat vert.

Comparer sur les mêmes documents et entrées : **historique M8 sans Qwen**, **S0 (LegalFr)**, **S2 n°2 sur develop `1aeb67545bd7e5f0f34f7b537db7d541a3f1343b`** et **S2 n°2 avec la revue groupée #46 `6f69bcc4d4b572995e11433fd6a0eb474b0d14f8`**. Consigner le SHA de toute exécution et le chemin réel du profil, le CPU, les versions/empreintes du modèle et du runtime et l'activation d'assistance. Ne pas appeler « M8 » un repli non vérifié de S2 ; si M8 tourne avec la couche applicative de develop, le signaler explicitement comme chemin historique dans ce checkout et non binaire d'époque. Aucune optimisation neuronale et aucun réglage après lecture des résultats. Les détails d'essai qui ne peuvent pas être obtenus sur un bras restent non mesurés.

**Séparation des preuves :**

1. Détection : rapport réel avant intervention, positifs/négatifs à bornes strictes en octets UTF-8, métriques par document et catégorie. Rappel des plages entièrement couvertes et partiellement couvertes distinct de celui à bornes et catégorie exactes. Les suggestions ambiguës et les éléments qui ne sont finalement pas masqués ne sont pas des substitutions.
2. Préparation et revue : résultat Rust natif (y compris conflits typés et erreurs), compte de substitutions actives, obligations par état, décisions et actions qui les résolvent. Les conflits autorisés à l'ouverture peuvent être présentés pour décision ; aucune exception ne dispense d'une préparation valide avant export. Le frontend Windows doit tester au moins l'import réel d'un document long et son parcours complet sans backend simulé, y compris qu'une décision obligatoire non résolue ne laisse pas exporter.
3. Export : remplacement réellement appliqué, source inchangée, intégrité, comparaisons avec les invariants métier, propriétaires rapprochés à tort/séparés ou indécidables ; réouverture et restauration octet pour octet. Rapporter l'identité avant revue, les rapprochements proposés **non filtrés**, puis les effets de confirmations synthétiques supervisées par l'oracle. Un pseudonyme homographe ou rendu sous forme d'initiales ne suffit pas à prouver un propriétaire commun ; une référence d'identité certaine ou une correspondance vérifiée du dictionnaire est nécessaire.
4. Ergonomie : mesurer les gestes de décision réels là où WebView2 pilote les contrôles (un clic de groupe, les exclusions/corrections éventuelles, puis les actions individuelles). Préciser le scénario, compter les actions d'ouverture/export à part. Native Rust peut fournir une simulation transparente ou une borne théorique ; elle ne se substitue ni à une mesure UI ni au temps humain. Mesurer le gain contre le traitement occurrence par occurrence **et** contre le mécanisme historique, sans soustraire deux fois un même groupe.
5. Horloge : publier l'inférence et la préparation séparément ; marquer quels compteurs incluent le chargement du modèle, l'import ou l'IPC. Ne pas confondre durée murale CPU, cycles CPU et temps de revue humaine. Déclaration de profil attendue et terrain comparable, pas de fausse précision quand une mesure manque.

## 3. Critères bloquants proposés, figés avant le premier rejeu

Ces seuils sont des **objectifs produit**, pas des paramètres du moteur. Ils ne sont ni déduits des 616 décisions rapportées ni optimisés sur les quatre sorties. Le tableau distingue le socle technique et les seuils d'utilisabilité professionnelle. Un premier run rouge est une information ; un seuil non adopté ou non instrumenté demeure une lacune d'acceptation, et ne doit pas valoir succès.

| Porte | Objectif initial (par document, sauf mention) |
|---|---|
| Parcours complet | 100 % des documents attendus évalués, du rapport de détection à l'export vérifié. Chaque configuration expose son dénominateur fixe. Une erreur de préparation, un document bloqué/non évalué ou un scénario Windows attendu ignoré ne peut jamais être compté comme réussite. Un blocage sûr compte comme telle dans la métrique de sécurité et comme **échec** dans le taux d'exports réussis. Une préparation réussie doit avoir un nombre non nul de substitutions sur chaque témoin positif après les décisions prévues. |
| Confidentialité et intégrité | Zéro plage critique absente ou partiellement protégée dans les sorties, zéro invariant métier explicite modifié, zéro fusion de deux propriétaires certains dans les sorties, et restauration **100 % octet pour octet** après réouverture. Couvrir les cas de blocage de l'export tant qu'une obligation subsiste, sans écrire de sortie non approuvée. Maintenir REG-04 et les contrôles existants sans dérogation. |
| Qualité de détection | Au moins **85 % de précision** et **80 % de rappel** à bornes et catégorie exactes, en micro-moyenne sur le lot ; au moins **98 % des mentions sensibles intégralement protégées** à l'export **par document**, sans créditer les couvertures partielles. Rapporter le détail par document et catégorie et le rappel indépendant de la catégorie. Rapporter séparément faux positifs métier, noms communs, numéros de département, dates, références et montants. |
| Charge de revue | Au plus **12 décisions obligatoires pour 1 000 mots** par document, selon le décompte des unités séparées par espaces ; les actes courts disposent d’un budget minimum de **6** décisions afin de ne pas confondre une forte densité légitime avec une charge excessive. Ce plafond est sur les décisions en entrée, pas un nombre de clics. L'acceptation d'un gain de gestes exige des actions réellement exercées dans le scénario WebView2, avec décisions restantes et résultat exporté vérifiés. Contre la revue individuelle et la référence historique, noter la différence, y compris si elle est nulle ; un calcul théorique reste une estimation. |
| Latence (cibles à confirmer) | Bornes proposées sur runner Windows CPU nominal : 180 s par document de 20–50 pages pour l'inférence de bout en bout à chaud (chargement initial signalé séparément), 5 s pour la préparation native sur chaque état clé du scénario. Un dépassement n'est pas masqué par un retry ni inclus comme succès. Confirmer le budget sur les postes professionnels avant de transformer la vitesse d'un runner partagé en engagement utilisateur. |

Le **comparatif** doit pouvoir archiver les résultats de configurations existantes qui ne passent pas une porte ; il ne constitue jamais une validation automatique de ces profils historiques. Le verdict d'acceptation du candidat ne devient vert que lorsque toutes les portes **adoptées et implémentées** sont vérifiées sur le périmètre attendu. Pour éviter qu'un nouveau label vert soit pris pour une qualification complète, toute porte produit prévue mais pas encore exercée doit être listée comme **non qualifiée**, par exemple une mesure native des gestes qui n'existe pas encore pour un profil. Les preuves sauvegardées sont des agrégats, versions, empreintes des données fictives et états du parcours, pas des données issues du poste de l'utilisateur. Aucune comparaison ne donne l'autorisation d'intégrer, de publier ou de changer le moteur.

## 4. Exécution de cette première qualification

La workflow `legal-product-acceptance.yml` épingle les deux checkouts ci-dessus.
Le test Rust est ajouté au seul binaire de test sur une copie de travail et n’est
pas livré dans le logiciel. L’interface WebView2 utilise le vrai ZIP CPU-only
#46, compilé avant de superposer les seuls scripts de test. Le scénario UI
mesure les clics effectivement nécessaires sur ACC-01, y compris les
confirmations groupées valides quand elles sont proposées ; il ne chronomètre
pas un avocat et ne rejoue pas les quatre interfaces. Les comparaisons de
gestes entre profils Rust restent des bornes, pas des gains observés côté UI.

Les six PDF paginés documentent la longueur et permettent une extension
ultérieure ; cette campagne traite leurs TXT canoniques avec offsets vérifiés.
Elle ne qualifie pas l’extraction PDF ni l’OCR. Les durées d’inférence incluent
le chargement à froid le cas échéant ; leur ventilation et le coût produit
sont publiés, mais le budget de latence n’est pas encore une porte bloquante.

Le lot est figé par `benchmarks/legal-fr-acceptance/manifest.json`.
Avec Python 3.12 : `python -B benchmarks/legal-fr-acceptance/corpus.py build --out DOSSIER_NEUF`.
Aucune règle de protection de branche n’est modifiée par cette PR. Pour une
qualification de release, il faudra rattacher cette porte à la révision
candidate et conserver les quatre références et les échecs du premier run.

## 5. Deux verdicts et sélection du candidat

- **Qualification infrastructure** : corpus intègre, harnais testé, six
  scénarios réellement observés sur chacun des quatre profils, preuve du vrai
  parcours WebView2 et exécution de REG-04, rapports complets rattachés au
  commit et aux données attendus. Un blocage produit observé peut être un
  résultat valable pour la mesure. Un test omis, un rapport absent, un
  sélecteur WebView2 introuvable, un échec de compilation ou un incident
  non classé ne constitue pas un résultat produit fiable.
- **Acceptation fonctionnelle produit** : applique les critères ci-dessus à
  l'issue de la qualification de l'infrastructure. Un échec constaté reste un
  job rouge ; l'absence d'une mesure fiable laisse ce verdict non évalué.
- **Contrôle d'intégration** : le gate exige l'infrastructure et vérifie que le
  verdict produit a effectivement été rendu. L'exception de démarrage ne
  concerne que les PR #47 et #49 issues du dépôt et dont le diff est limité
  aux tests, fixtures et documentation autorisés. Elle autorise l'intégration
  de l'infrastructure malgré un échec produit constaté ; elle ne change pas
  le verdict produit. Une PR ultérieure est évaluée sur son SHA de tête et
  doit passer les deux verdicts.

Le lancement manuel accepte un SHA complet explicite. Les trois profils de
référence M8, S0 et S2 restent épinglés. Le bootstrap des deux premières PR
teste le moteur de #46 sans modifier les références et consigne toujours le
SHA réellement compilé. Aucun run v1 antérieur n'est réécrit. Le dépôt peut
requérir le contrôle d'intégration comme statut obligatoire, sans modifier
ni contourner les règles de protection existantes.
