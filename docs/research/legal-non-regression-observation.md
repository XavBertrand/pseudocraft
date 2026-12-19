# Acceptation juridique : observation relative et qualification absolue

## Statut de cette PR

Ce n’est ni un contrôle obligatoire ni une autorisation de fusion. Pas de changement aux règles GitHub, aux deux workflows absolus V1/V2, à leurs oracles, seuils, budgets ou conclusions. Leur bras historique `s2-develop` vaut `1aeb675` : il ne remplace jamais le SHA exact de la branche cible d'une PR. L’observation ne déclare pas une release qualifiée.

La phase courte vérifie le contrat et les cas synthétiques **avant** de réserver un runner natif. Elle ne prétend pas résoudre les insuffisances historiques de la qualification produit. Pour la PR57, préparer une mesure distincte sur son head final et sa base GitHub exacte `develop`. Ne pas prendre un candidat de CI ou un commit de fusion synthétique pour le head. Une nouvelle base ou un nouveau head rend le rapport précédent périmé.

## Quatre résultats, et des protections non compensables

1. **Régression bloquante** : nouvelle exposition, perte de protection obligatoire, nouveau faux rapprochement, altération d’un invariant, perte d’intégrité, export auparavant refusé devenu possible sans preuve de confidentialité, ou perte de restauration vérifiée. Le détecter par document et occurrence : une nouvelle fuite n’est jamais compensée par une ancienne fuite corrigée.
2. **Preuve invalide ou incomplète** : source différente, chaîne de production non fiable, manque de preuve, couverture inégale, double ou absence de clé. Comptes agrégés seuls insuffisants. Deux refus légitimes sur le même garde peuvent être comparables jusqu’à ce garde, mais ne prouvent aucun fait sur les étapes non atteintes.
3. **Arbitrage requis** : une amélioration de protection peut ajouter de la revue. Quand le coût, la précision, le rappel ou la disponibilité des parcours changent sans violer les garde-fous, montrer les différences appariées, leur détail par document et la raison mesurée. Ne pas décider automatiquement dans un sens ou l’autre. Tout arbitrage futur doit être explicite, tracé, borné à la paire exacte et ne peut pas annuler un défaut impératif.
4. **Non-régression observée** : conclusion limitée au panel et aux étapes comparables attestées. Ce n’est ni un certificat de qualité absolue ni une permission GitHub.

L’acteur natif ne reçoit pas les réponses du Gold. L’évaluateur de confiance, sur un flux distinct, peut joindre des identifiants opaques aux résultats produits. Le candidat ne peut ni fabriquer l’attestation de référence, ni s’attribuer l’autorité de valider ses propres oracles. Le rapport public ne contient que des agrégats, sans texte ou valeur détectée. Sans attestations « base » **et** « head » assez fines, le verdict reste inobservable, jamais vert par défaut.

## Coût et réutilisation

Mesures de **minutes d’exécution des jobs**, non durée murale de la campagne ni facture. Elles proviennent des deux campagnes existantes sur `0ffd051`, timestamps GitHub `started_at/completed_at`, en excluant les jobs sautés, mais en comptant les jobs exécutés puis rouges. Le script `measure_ci_cost.py` accepte la réponse complète de l’API jobs d’une tentative et signale les jobs encore actifs.

| Campagne observée | Windows | Linux | Plus long job Windows |
|---|---:|---:|---:|
| [Juridique V1](https://github.com/XavBertrand/pseudocraft/actions/runs/50234473298) | 78,23 min | 0,62 min | 32,57 min |
| [Juridique V2](https://github.com/XavBertrand/pseudocraft/actions/runs/50234473263) | 76,07 min | 0,75 min | 28,95 min |
| [Précontrôle d’isolation](https://github.com/XavBertrand/pseudocraft/actions/runs/50482173832), job Linux seul | non compté | 0,30 min | non compté |

À partir de la V2 seulement, un nouveau couple Rust + WebView2 des deux côtés représenterait **environ 101 minutes Windows** si les durées historiques se reproduisaient : 22,53 + 28,95 + 2 × 24,58. Avec preuve candidat Rust et WebView2 *strictement* réutilisable, le bras relatif supplémentaire serait de l’ordre de **54 minutes Windows** (28,95 + 24,58). Ce sont des budgets indicatifs, pas une mesure de la nouvelle voie ni une promesse de coût. L’enveloppe réelle dépend de la compilation, des échecs précoces et des scénarios exécutés. Aucun coût tarifaire n’est déduit.

En observation initiale, aucun runner Windows supplémentaire n’est réservé par le précontrôle. Le seul véritable gain attendu vient de rejouer moins de calculs **identiques** : même SHA et même arbre pour le bras, mêmes artefacts d’entrée, corpus et oracles, mêmes versions et options, outil/commande/profil/environnement Windows et WebView2 attestés, exécution complète, fidélité des preuves par occurrence et contrôle d’export/restauration exacts. La clé de compatibilité inclut le chemin d’exécution : un rendu navigateur, une trace Rust seule ou un export antérieur sur une autre révision ne font pas un témoin natif réutilisable. Ni V1/V2 agrégés, ni le bras historique `1aeb675`, ni un artefact incomplet ne peuvent aujourd’hui remplacer le rejeu de la base réelle de PR57. Réutiliser un binaire vérifié n’est pas réutiliser son résultat.

## Opérations administratives séparées, futures

1. Qualifier l’observateur en lecture seule : tests de contre-exemples, preuve d’origine agrégée, puis mesures appariées de PR57 et au moins un contrôle où une régression connue est refusée.
2. Définir les responsabilités de l’arbitrage (dont des contrôles de récusation appropriés), les limites, la validité exacte et le renouvellement lorsqu’un SHA change.
3. Après validation du propriétaire seulement, rendre obligatoire sur `develop` le **nom et la source vérifiés du nouveau contrôle relatif**, sans exemptions silencieuses. Ne pas utiliser un simple nom de status qu'un autre workflow pourrait créer. Les tâches absolues restent visibles et restent des conditions de qualification d’une release même si leur rôle dans la fusion d’intégration évolue.
4. Vérifier la configuration résultante sur une PR témoin, y compris les verdicts rouges et incomplets; ne pas imaginer de passe-droit si la visibilité des rulesets est partielle. Aucun de ces réglages n’est effectué dans cette PR d’observation.
