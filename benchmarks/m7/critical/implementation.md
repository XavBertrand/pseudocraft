# M7.1 — Identifiants directs : périmètre et validation

La détection exige à la fois un libellé et une forme bornée de valeur. Les
groupements typographiques sont interprétés sans modifier le texte source :
les substitutions conservent les offsets UTF-8 d'origine. Le code ne recherche
pas des suites de chiffres arbitraires derrière un libellé et ne traverse pas
les cellules ou les lignes vides pour reconstruire une valeur. Une clé de
contrôle est un indice de format, pas une preuve d'identité ; une clé erronée
ne rend pas public un numéro clairement identifié dans un champ explicite.

Les preuves déterministes complètes écourtent les chevauchements avec les
candidats partiels, avant GLiNER. Les anciennes règles, les validations et
le contrôle final d'export sont conservés. Une carte d'identité est une
catégorie séparée ; elle reçoit un alias neutre et réversible. L'interface
traduit la nouvelle catégorie, sans changer le parcours de revue. Les libellés,
poids et paramètres GLiNER sont inchangés.

Le périmètre ne garantit pas la détection de numéros isolés, des formats
nationaux atypiques, de tout libellé OCR déformé ou des suites tronquées.
Une chaîne synthétique ne constitue pas un identifiant valide au sens
administratif, même avec une clé correcte. Les résultats du lot indépendant
ne servent pas à introduire de nouvelles exceptions : conserver ses octets et
ses annotations pour mesurer tout changement ultérieur. Les futurs
ajustements doivent s'appuyer sur un corpus de développement distinct.

## Rejouer

- Ouvrir deux worktrees (référence et moteur candidat). Lancer chaque outil
  depuis son worktree : le banc inscrit le `HEAD` courant dans ses rapports.
- Vérifier le [corpus figé](README.md), les poids GLiNER et ONNX Runtime via
  les [instructions M7](../reproduce.md). Utiliser exactement le même
  corpus JSON, profil et environnement sur chaque moteur.
- Exécuter le profil `regression` sur `benchmarks/m7/corpus.json`, puis
  `full` sur le lot indépendant et sur le corpus public matérialisé
  avec `external_corpora.py --profile baseline --datasets gretel-fr-finance fr-pii-bench openpii-fr`.
  Conserver séparément les résultats agrégés bruts. Un `FAIL` avec rapport
  doit être examiné : les erreurs d'intégrité OpenPII sont un résultat du
  moteur évalué, pas un droit de désactiver la garde.
- Comparer chaque paire avec `m7_qualification -- compare` et consolider
  avec `python benchmarks/m7/critical/compare_protection.py --pair Indépendant avant.json apres.json --json bilan.json --markdown bilan.md`.
  Répéter `--pair` pour chaque corpus. Pour CNI, comparer les résidus masqués,
  pas le score NER typé de l'adaptateur historique.

Aucun modèle ou binaire n'est publié. La qualification spécifique aux PDF et
au confinement reste du ressort des contrôles Windows existants.
