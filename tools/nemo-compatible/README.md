# NeMo-compatible · N1–N3 (développement uniquement)

Branche indépendante de PseudoCraft M8, base `1220675d1ee197bf14d1cfbb7614ed8261c7efd2`.
La frontière de conformité est `final_entities`, avant remplacement. Ni Rewrite, ni Substitute, ni modification du moteur M8.

| Référence | Gel initial |
|---|---|
| NeMo Anonymizer officiel | `9fbf71351c4a5b9c94334eb655e6c8f6f7579bc9` |
| GLiNER2 | `2.1.0`, CPU, float32 |
| Checkpoint | `fastino/gliner2-privacy-filter-PII-multi@59894c087cb2923b01f337d4ee72f6ff84d5bdd6` |
| LLM témoin | Qwen2.5-1.5B-Instruct Q4_K_M, SHA-256 `6a1a2eb6d15622bf3c96857206351ba97e1af16c30d7a74ee38970e434e9407e` |
| Détection originelle | 128 mots, recouvrement 32, lot nominal 32, seuil 0,30, `flat_ner=false` |

`fixtures/n1.json` contient uniquement quatre documents fictifs rédigés pour un test de câblage (Unicode, OCR simulé, homographes, conflits). Aucun document juridique réel, aucune modification du corpus #39. Aucune annotation n'alimente le moteur. Ces cas ne constituent pas une mesure de qualité métier.

## Points de passage

1. **N1** : véritable NeMo après provisionnement, boucle locale et réseau sortant bloqué, aucun fournisseur distant ni télémétrie. Traces synthétiques isolées, réponses exactes par requête et tentative, paramètres effectifs et empreintes. Qwen n'est pas le GPT-OSS-120B de l'amont ; les budgets et adaptations de protocole doivent être explicités.
2. **N2 A → B** : confronter PyTorch officiel au graphe ONNX du même checkpoint, d'abord avec la même préparation et le même décodage Python. Un ONNX tiers n'est pas une preuve de parité du checkpoint épinglé.
3. **N2/N3 B → C** : confronter préparation, tokenisation, segmentation et décodage Rust/ONNX au chemin B qualifié. Recenser toute différence de candidat au voisinage de 0,30 ; une tolérance numérique ne permet pas de l'ignorer.

Un résultat non mesuré reste non qualifié. Aucun N4–N8, aucune utilisation du lot final, aucun modèle dans Git, aucun pack ni release, aucune intégration moteur dans ce chantier.

## Lecture des verdicts A/B

`qualified_ab_full_tensors` et `raw_encoder_within_tolerance` conservent
le contrôle intégral d'origine, avec les écarts détaillés. Le résultat
bloquant pour B/C est `qualified_ab_functional` : une différence numérique
du tenseur encodeur n'est non bloquante que si la consommation réelle
de chaque lot a été vérifiée avec le processeur Python officiel et
qu'aucune coordonnée hors tolérance n'atteint les représentations de mots
ou de schéma. Les tenseurs consommés, les formes, les valeurs non
finies, les logits de détection, les scores, les passages du seuil et les
candidats finaux restent contrôlés aux mêmes tolérances. Un verdict
fonctionnel vert ne signifie ni égalité numérique brute ni conformité
du pipeline NeMo complet hors des témoins utilisés.
