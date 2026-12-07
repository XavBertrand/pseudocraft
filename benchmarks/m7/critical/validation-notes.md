# M7.1 — Contrôles de qualification

- Le [commit de gel](https://github.com/XavBertrand/pseudocraft/commit/240173e76c1626c1cc59d792195a78bad3f264fe)
  est antérieur à toute modification du moteur. L’empreinte du lot de 49
  textes n’a pas changé depuis ce commit. Les cas de développement se
  trouvent dans les tests Rust séparés. Les résultats du lot indépendant
  ne servent pas à ajuster les règles à partir de cas individuels.
- Le modèle, ses labels et le code d’inférence ne changent pas. Le garde
  ne change ni de logique ni de conditions ; le nouveau type CNI est
  ajouté aux identifiants critiques soumis aux contrôles existants.
  Les tests vérifient son refus d’exclusion, la restauration exacte et
  la relecture du dictionnaire.
- Les documents non exportés ne comptent pas comme protégés. La
  transition est calculée sur le même document, indépendamment de la
  transition de ses voisins. Pour deux exports, une hausse de résidus
  dans une catégorie, une perte métier ou un défaut d’intégrité
  l’emporte sur tout gain dans une autre catégorie. Un nouveau
  non-export figure dans la catégorie « nouvellement bloqué » et sa
  cause précise reste visible dans la matrice des statuts.
- Pour les cohortes historiques, si le rapport ne permet pas de
  distinguer plusieurs mentions d’une même catégorie du même
  document, le résultat présente des bornes, pas des appariements
  inventés. Une revue obligatoire, un blocage de garde ou une erreur
  technique n’est jamais une mention protégée.
- Les prédictions sans recouvrement annoté évaluent la détection,
  pas le sur-masquage avéré. Les contrôles de conservation du texte
  métier sont mesurés seulement aux endroits annotés à cet effet.
  Les cas CNI projetés dans l’ancienne catégorie `case_id` comptent
  pour les résidus mais pas pour cet indicateur typé.
- Le CPU processus et le pic RSS ne sont comparables que lorsque
  le protocole est identique. Un benchmark consolidé par lots n’a
  pas le même coût de chargement qu’une passe monolithique. Les
  chargements concurrents dans la première tentative de mesure
  ont été interrompus par l’environnement ; ils ne constituent ni
  des erreurs moteur ni des points de mesure utilisables.
- La comparaison PDF/OCR repose sur le lot des quatre PDF synthétiques
  de la sonde M7 : un natif, trois OCR sous LPAC. Les rapports mesurent
  le TXT relu du disque et sa restauration, pas une promesse de
  protection sur des PDF réels ni de fidélité de l’export Markdown.
