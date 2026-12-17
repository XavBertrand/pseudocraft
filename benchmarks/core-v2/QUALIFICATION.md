# Qualification transitoire de Core V2 isolé

La dérogation ne porte que sur le **verdict fonctionnel du produit historique**
lorsque l'application est inchangée et n'utilise pas Core V2. Les verdicts produit
v1/v2 restent des jobs distincts, rouges lorsque le comparateur retourne un échec
fonctionnel authentique. Annulation, scénario manquant, rapport incomplet ou
erreur du harnais ne sont jamais des échecs fonctionnels admissibles.

## Périmètre et retour automatique au régime produit

Sur une PR du dépôt, le classificateur calcule la différence des deux arbres
Git exacts, sans détection de renommage, et refuse le mode isolé si la base
n'est pas ancêtre du candidat. Il exige un changement de code/manifeste Core V2,
avec uniquement des fichiers ordinaires et non exécutables dans une liste
fermée : sources/tests Rust, manifestes/verrous des deux workspaces autonomes,
et documentation Core V2. Toute autre modification, seule ou combinée,
relève du régime produit : application, workspace racine, harnais produit,
politique de qualification, captures, corpus, oracles, références et autres
fichiers du dépôt. Les dossiers, branches et étiquettes ne confèrent aucun droit.

Pour les jalons suivants, le classificateur et le vérificateur sont lus depuis
le **commit de base**, pas depuis la PR. L'introduction de la politique est
réservée à la PR #50 sur la base historique exacte `02b698c` et au socle
`d685aff` déjà audité : seuls les sept fichiers de cette politique et de ses tests peuvent
différer de l'arbre du socle. Le contrôle Cargo vérifie aussi que le workspace
du produit et ses dépendances directes n'incluent aucun des deux paquets Core V2.
Tout raccordement futur requiert une PR normale et l'acceptation produit
complète, sans exception Core V2.

## Preuves d'intégration requises sur le même SHA

1. **Infrastructure v1 et v2**, incluant les exécutions Rust et WebView2 réelles,
   puis les deux contrôles d'intégration. Le produit est testé sur le candidat,
   non sur un ancien SHA substitué. Aucune modification du comparateur ni de
   ses critères.
2. **Core V2**, rattaché au contrôle d'intégration v2 : tests du classificateur,
   Rust, Rustfmt et Clippy strict des deux workspaces. Hors provisionnement
   préalable des seules dépendances Rust verrouillées, deux rejeux sur des
   corpus reconstruits à neuf sous filtre réseau. Les six dossiers, les
   références historiques et les empreintes des entrées doivent correspondre.
   Les deux rapports doivent être identiques hors temps d'exécution. Pour
   le socle initial, le rapport complet hors temps doit aussi correspondre
   exactement à la référence figée.
3. **Windows et confidentialité** restent des contrôles distincts et
   obligatoires, notamment `windows-experimental` et
   `Confidentialité · non-régression` ; vérifier leur succès sur le SHA
   candidat, pas sur un précédent SHA. Ne pas intégrer une PR pendant un
   contrôle en cours ni considérer `skipped` comme vert. Aucune règle de
   protection GitHub n'est modifiée.
4. Archiver les rapports synthétiques et conserver le verdict produit négatif
   dans son workflow. Le feu vert du mode isolé ne qualifie ni une exportation
   réelle ni la confidentialité métier de Core V2.

Une modification de cette politique elle-même ne peut pas se qualifier comme
un jalon Core V2 isolé ordinaire. Ne pas ajouter de dérogation par nom de
branche ni élargir la liste des fichiers pour absorber un raccordement produit.
