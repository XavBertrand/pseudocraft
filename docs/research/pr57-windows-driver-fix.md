# PR #57 : correctif de pilotage de la restauration WebView2

Le [rouge reproductible](https://github.com/XavBertrand/pseudocraft/actions/runs/50472213617)
sur la deuxième révision contrôle la même révision et le même alias côté Rust :
`backend_alias_exact=true`, `backend_file_exact=true`, `scope_exact=true`.
Le clear WebDriver est visible dans le DOM, mais la saisie suivante laisse
une valeur inexacte ; le panneau restauré contient alors quatre segments de
restauration et des littéraux résiduels. L'entrée est fautive avant le calcul Rust.

Le correctif fait appel à l'action visible Effacer, attend l'état React
vide et stable, puis effectue un collage natif vérifié à l'identique.
Les chaînes intégrales et la révision productrice sont comparées à chaque
étape. Il ne modifie aucun comportement de l'application ou du moteur.
La sélection de deux révisions distinctes, le redémarrage réel et les
assertions d'égalité demeurent. Pas de fallback, d'attente arbitraire ou de
normalisation du résultat.

- [Banc de régression](https://github.com/XavBertrand/pseudocraft/commit/2e5857d82cc883b47a0ce9a34693697897159108),
  séparé, avec les modes diagnostic legacy et fixed.
- [Qualification Windows](https://github.com/XavBertrand/pseudocraft/actions/runs/50473541740),
  trois exécutions indépendantes du scénario avec réouverture ; 18,59 s,
  19,53 s et 36,14 s hors build, chacune sans texte résiduel.
- Tests locaux du pilote :
  `python3 -B -m unittest discover -s scripts/windows-webview-e2e -p 'test_restoration_driver.py'`.
## Isolation du lanceur général

La sonde partagée `scripts/windows-webview-e2e/run.py` est revenue aux octets
figés de V1/V2. Le lanceur général prépare dans son répertoire temporaire
un pilote dérivé au moyen de deux substitutions locales et contrôlées :
l'empreinte du résultat doit être exactement celle du pilote qualifié
sur les trois premiers runners. Tout écart de source, de substitution ou
de résultat interrompt la préparation. Aucun oracle ni aucune empreinte
des évaluateurs V1/V2 n'a été changé. Le même chemin préparé est employé
par le témoin natif et la suite Windows générale.

La vérification courte contrôle les 15 empreintes de staging avant les
constructions longues, et la branche de diagnostic exécute les tests
complets des deux stagers synthétiques puis le témoin natif réel. Les
critères absolus V1/V2 et les conditions de fusion restent inchangés.
