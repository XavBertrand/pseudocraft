# Comparaison B1 / A / B / A+B, hors produit

1. Rejouer les captures publiques ACC V2 sous Rust, avec N0 absent de l'exécutable,
   source et capture vérifiées. Le passeur Rust ne lit ni annotations, ni O5.
   Les quatre bras repartent du même plan, n'appliquent aucun choix implicite
   et émettent uniquement géométries, catégorie, provenance, propositions et
   état du parcours. Les groupes doivent être disjoints et encore en revue.
2. Après l'arrêt du passeur, ouvrir le scoreur Gold séparé, vérifier le manifeste,
   puis classer chaque groupe **entièrement correct**, **contaminé** (plus d'un
   titulaire certain) ou **non scoré**. Un groupe est contaminé même si une seule
   occurrence sur 90 est en désaccord. Une absence de référence n'est pas négative.
   Aucun groupe Gold n'est renvoyé au moteur ni accepté par le scoreur.
3. Distinguer plan Rust, proposition, confirmation simulée et interaction réelle.
   Dans ce premier panneau, une proposition de préservation toujours obligatoire
   ne diminue pas le nombre de lignes Rust ni le nombre de confirmations.
   La proposition de groupe n'économise contrefactuellement que n−1 confirmations
   si toutes ses occurrences sont exactes et de même titulaire. Les groupes
   contaminés ou inconnus ne reçoivent aucun crédit. La fraction O5 est relative
   au même document, même capture et même B1, ne vaut pas une mesure UI.
4. Un contrôle d'export non exercé reste non exercé (null pour les métriques).
   Les témoins indépendants d'export avec confirmations explicites vérifient que
   les gardes restent actifs, que la restauration est exacte et que toute erreur
   stoppe l'opération atomique. Un nouvel export qui n'a pas d'équivalent apparié
   de B1 reste à valider séparément : compter ses critiques non couvertes et ses
   invariants touchés, sans assimiler absence de fichier B1 à absence de protection.
5. Le scoreur distingue recouvrement d'une référence sensible et preuves explicites
   de préservation. Une proposition de mise en clair qui touche un sensible n'est
   pas comptabilisée comme réussite. Aucune proposition n'est lue comme une
   permission par l'export. Conserver intégralement IBAN/Gretel et les autres mandats.

Contrat : `documents[ACC-n].arms[arm]` avec `pending`, `groups` (membres),
`preserve` (plages), `export` (verdict, et seulement si publié plages réellement
protégées et restauration vérifiée). Chaque plage possède des bornes UTF-8
semi-ouvertes et une catégorie Rust. Le banc n'archive que les agrégats ;
le registre blind avec offsets reste éphémère. VAL et TEST exclus.

```sh
python3 -B -m unittest -v
python3 -B score.py --blind "$TMP/blind.json" --oracle "$TMP/o5.json" \
  --corpus "$TMP/corpus" --output "$TMP/factorial-aggregate.json"
```
