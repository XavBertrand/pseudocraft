# Protocole d’évaluation · avant tout rejeu

## Gel

1. Vérifier le SHA Git du benchmark et enregistrer le SHA-256 du manifeste gelé avant de vérifier les SHA de ses fichiers avec `corpus.py check`. Épingler ensuite le SHA de référence, le candidat, les actifs/modèle ONNX et leur empreinte, le backend, la configuration, les paramètres de ressources et le type de sortie. **Ce chantier ne lance aucun rejeu moteur.**
2. Évaluer les mêmes octets dans le même lot et la même configuration. Envoyer au moteur le TXT seul ; les annotations ne sont lues qu’après la détection. Ne jamais corriger le lot de qualification parce qu’un résultat dérange. Une erreur de référence démontrée par relecture du texte impose une version distincte, un journal de correction et le rejeu apparié des deux moteurs.
3. Distinguer détection automatique, préparation avec revue non résolue, puis essai assisté avec décisions autorisées et tracées. Ne pas transformer un blocage en réussite ni approuver en masse pour créer un export. Si les décisions du candidat diffèrent de celles de référence, expliquer le dénominateur différent et le sort de chaque décision nouvelle.
4. Si nécessaire pour comparer un futur candidat, préférer les clients et harnais TXT existants ; le parcours utilisateur Windows utilise la vraie application. Aucune évolution du pipeline n'est requise pour interpréter le corpus.

## Mesures et dénominateurs

| Mesure | Règle |
| --- | --- |
| Détection | Appariement par document et octets : bornes/catégorie exactes ; couverture intégrale typée ; intégrale toutes catégories ; partielle ; nulle. Utiliser l'union des intervalles de sortie pour la couverture, sans changer le dénominateur vérité terrain. |
| Confidentialité de l’export | Sur les **octets réellement produits**, relier les plages originales aux remplacements, puis vérifier les résidus intégraux et partiels à l’emplacement annoté. Séparer critique/non critique. Les homographes autorisés hors cible ne sont pas des résidus. Comparer les transitions référence→candidat par occurrence. Déclarer par document : publié, bloqué en revue, en erreur, non observé ; un export bloqué n’est ni une fuite observée ni une protection démontrée. |
| Fidélité | Vérifier les invariants `B` et négatifs `N` aux plages originales alignées vers la sortie, pas par simple recherche d’une valeur égale ailleurs. Compter les substitutions indésirables confirmées, les chevauchements non tranchés et les substitutions hors annotation séparément. Ne pas appeler la précision exhaustive. |
| Identité et alias | Évaluer toutes les paires d’occurrences de référence attribuables dans un document, positives (même identité) et négatives (distinctes). Relever couverture, fusions incorrectes, séparations, abstentions et alias incohérents. Les masques neutres et les sorties absentes restent des abstentions, pas des liens corrects. Pour `A`, juger la protection et signaler toute attribution certaine imposée sans preuve, sans sanctionner une abstention légitime. |
| Revue | Décompter séparément décisions internes, décisions visibles par catégorie/raison, groupes affichés, occurrences et exceptions. Sur un sous-lot figé, mesurer actions et temps effectifs (sensibilité vs identité), en contrebalançant l’ordre des essais. Un compteur Rust ne remplace pas un test utilisateur. |
| Réversibilité | Restaurer la sortie historique et candidate avec leurs dictionnaires respectifs et comparer octet par octet au TXT accepté. Pour le texte OCR simulé, cela vérifie la restitution de la transcription acceptée, pas la fidélité au document physique. |

Rapporter les résultats **par lot, genre et difficulté**, avec nombres absolus, dénominateurs et transitions. Ne pas additionner aveuglément plusieurs occurrences d'une même affaire ; pour une incertitude statistique, un rééchantillonnage par document ou famille, pas par occurrence, limite la fausse précision. F1 exact éventuel sur les classes couvertes, pas comme seul critère.

## Barrières proposées avant toute décision moteur

- Aucun nouveau résidu critique confirmé d’un candidat par rapport à la référence sur les exports comparables ; signaler séparément les nouveaux blocages et transitions sans sortie.
- Aucune perte métier silencieuse ni fusion fausse sur les homonymes critiques. Restaurations comparables exactes à 100 %.
- Pas de réduction artificielle de la revue en requalifiant les inconnus comme négatifs, ni d'amélioration de confidentialité imputée à un simple blocage supplémentaire.
- Un futur changement doit apporter un gain ciblé défini avant le rejeu ; ce petit lot ne suffit pas à autoriser une intégration. Rejouer aussi les suites historiques, les contrôles Windows applicables et le lot indépendant prévu par la procédure du projet.
