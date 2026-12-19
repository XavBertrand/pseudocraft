# Comparateur observationnel d’acceptation

Ce programme ne définit ni un seuil absolu, ni une exception d’intégration. Il ne lance aucune mesure, aucun modèle ni aucune campagne. Le comparateur V1/V2, ses limites et sa référence historique restent intacts.

```bash
python3 -B -m unittest discover -s benchmarks/legal-acceptance-non-regression -p 'test_*.py'
python3 -B benchmarks/legal-acceptance-non-regression/strict_compare.py \
  --contract trusted-contract.json \
  --base base-receipt.json --base-sha256 "$EXPECTED_BASE_RECEIPT_SHA256" \
  --head head-receipt.json --head-sha256 "$EXPECTED_HEAD_RECEIPT_SHA256" \
  --output fresh-aggregate.json
```

Le contrat de confiance provient de l’orchestrateur, pas du moteur testé. Il fixe le dépôt, le numéro de PR et le SHA complet de chaque rôle, le SHA de la suite et les empreintes des environnements, outils, profils et checkpoints, l’inventaire par scénario de sources et de corpus, et les clés d’assertions attendues. Les SHA des tickets de mesure sont fournis indépendamment après une récupération vérifiée. Le comparateur **ne vérifie pas lui-même l’identité de l’émetteur** : un hash reçu conjointement par un canal non authentifié n’autorise pas un ticket. L’orchestrateur doit vérifier l’autorité et la fraîcheur de l’événement avant et après la mesure. L’empreinte du binaire doit être vérifiée par le lanceur autorisé qui émet le ticket. Utiliser uniquement des identifiants opaques et du texte fictif dans ce circuit.

Les étapes `native`, `review`, `export`, `restore`, `reg04` sont obligatoirement explicites. Une portion exportée n’est jamais déduite d’un projet de remplacement. Un refus sûr attesté commun aux deux bras ne qualifie pas les stades aval : le verdict reste à arbitrer. Une nouvelle fuite critique observée, une protection perdue, un nouvel invariant touché, une nouvelle fusion erronée, un blocage nouveau, un échec REG-04 ou une restauration non exacte constituent des échecs bloquants. Les pertes de précision/rappel à périmètre comparable, une nouvelle fragmentation d’identité et une hausse de revue significative ou couplée à un gain de protection demandent un arbitrage ; aucune compensation par un autre dossier.

Un masque neutre ne compte qu’en phase export et une fois attesté par une preuve que l’orchestrateur a autorisée pour ce rôle, ce scénario et cette assertion précis. Il faut preuve du garde, de l’export effectif et de la restauration exacte. Il n’existe pas de nouvelle autorité métier : l’autorisation d’export n’est jamais dérivée du rapport du comparateur.

| Code | Verdict | Signification observationnelle |
|---:|---|---|
| 0 | non_regression_observee | Paire complète dans le périmètre déclaré, aucune perte ni compromis déclenché. Pas de qualification produit absolue. |
| 3 | arbitrage_requis | Compromis, fragmentation, ou portions non comparables à examiner. |
| 4 | regression_bloquante | Au moins un critère strict observé défavorable. |
| 5 | preuve_invalide | Schéma, provenance, exhaustivité ou exécution insuffisants. |

Les anciens résultats V1/V2 agrégés ne suffisent pas (historique `1aeb675` nommé develop, un seul parcours UI candidat, pas d’assertions appariées). Les injecter dans ce programme est explicitement refusé, pas interprété comme des zéros. Le seul artefact produit par le comparateur est un JSON agrégé, créé sans écraser un fichier existant. Les tests emploient 100 % de témoins synthétiques.

