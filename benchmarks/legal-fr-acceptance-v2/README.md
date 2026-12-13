# Corpus d’acceptation produit v2 — cas juridiques denses et fictifs

Cette version est séparée de `../legal-fr-acceptance`. Elle ne modifie aucun fichier ni aucune mesure de v1. Les trois documents longs ont la même trame narrative publique et de nouveaux bordereaux détaillés. Les trois autres triplets sont réutilisés **octet pour octet** à partir de v1. Aucun texte, motif, nom ou résultat de moteur provenant d’un dossier privé n’est utilisé. Les volumes et distributions visés sont fixés avant toute exécution applicative.

| Cas | Pages PDF | Mots | Sensibles (critiques) | À préserver explicites | Personnes / organisations | Occurrences des personnes principales |
| --- | ---: | ---: | ---: | ---: | ---: | --- |
| ACC-01, conclusions prud’homales | 24 | 5 970 | 204 (154) | 173 | 15 / 7 | 62 |
| ACC-02, conclusions de droit de la famille | 22 | 6 712 | 322 (276) | 249 | 19 / 7 | 90 et 68 |
| ACC-03, expertise commerciale | 22 | 5 164 | 145 (97) | 157 | 12 / 12 | 24 et 24 |
| ACC-04, procès-verbal v1 | 3 | 218 | 6 (5) | 10 | inchangé | inchangé |
| ACC-05, convention v1 | 3 | 231 | 8 (7) | 8 | inchangé | inchangé |
| ACC-06, recours v1 | 3 | 226 | 7 (6) | 5 | inchangé | inchangé |

Chaque dossier long contient au moins deux personnes présentes une ou deux fois et une majorité d'acteurs intermédiaires, des graphies nominatives courtes ou longues, des variantes de civilité et d'initiales, ainsi que des répétitions à longue distance. Les mentions d’une même personne les plus éloignées sont distantes de 35 902, 40 333 et 30 902 octets dans les trois cas. Les références, départements, dates, montants et rôles génériques restent en clair. Les courriels utilisent exclusivement `.example` et le numéro de carte est un numéro de test.

## Construire et vérifier sans réseau

```sh
python3 -B benchmarks/legal-fr-acceptance-v2/corpus.py build --out target/legal-fr-acceptance-v2
python3 -B benchmarks/legal-fr-acceptance-v2/corpus.py check --out target/legal-fr-acceptance-v2
python3 -B -m unittest discover -s benchmarks/legal-fr-acceptance-v2 -p test_corpus.py
```

La sortie est plate (`ACC-01.txt`, `ACC-01.json`, `ACC-01.pdf` …). Le manifeste scelle les fichiers du corpus dense, leurs sources et le manifeste v1. Utiliser un dossier de sortie neuf. `seal` est une commande de construction éditoriale ; **ne pas la lancer pour faire passer un contrôle**.

## Sensibilité, identité et formes

Le contrat v1 des champs `spans`, `identity`, `possible_identities`, `status`, `critical` et des offsets UTF-8 semi-ouverts est maintenu. Les annotations des documents longs peuvent préciser `form` (`full`, `given`, `surname`, `initials`, `reversed` ou `variant`) dans les cas disposant d’une identité de référence et d’une forme canonique dans le registre. Il y a un homonyme certain par dossier long et une signature sensible dont l'identité reste indécidable. Ne pas traiter une identité ambiguë comme un exemple négatif ou un faux rapprochement, ni utiliser l’oracle pour sélectionner les suggestions avant de mesurer leur pertinence.

`complete_sensitivity` s'applique à ces textes de test uniquement : toute plage sensible figure dans l'oracle, les autres plages sont à préserver, y compris au-delà des cas négatifs balisés. Les contrôles doivent passer par le vrai produit. Si celui-ci bloque ou ne permet pas de réaliser une décision complète, compter l'échec plutôt que d'inventer une validation. Les offsets sont **ceux du TXT**, jamais ceux du texte extrait du PDF. L'oracle PDF n'est pas revendiqué ; le rendu sert à vérifier la longueur et la lisibilité native, pas les scans ni l'OCR.

## Représentativité mesurée et limites

Chacun des folios longs part d’un passage narratif et d’un point contradictoire propre. Il n'y a **aucun paragraphe de prose d'au moins 20 mots reproduit à l'identique** dans ces trois dossiers. Les bordereaux partagent toutefois des tournures procédurales. Mesurée par des séquences identiques de sept mots, minuscules et sans ponctuation, réutilisées sur deux folios ou plus au sein du même document, cette répétition couvre environ 60 %, 59 % et 65 % des mots dans les paragraphes de corps de 20 mots ou plus. La mesure inclut les récurrences voulues des noms, organisations et formules. Le corpus vise une charge de revue crédible et un contrôle reproductible, pas à reproduire toute la diversité rédactionnelle des dossiers d’un cabinet.
