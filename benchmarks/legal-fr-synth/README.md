# SynthDoc-Juridique-FR · v0.1

Corpus **entièrement fictif**, rédigé pour qualifier la pseudonymisation des documents juridiques français. Les documents ne sont ni tirés de dossiers réels, ni des modèles d'actes à utiliser. Cette première livraison vise des textes et annotations suffisamment variés pour être relus ; elle ne prétend pas atteindre la cible progressive de 150 documents ni représenter tous les contentieux.

- [Inventaire de l’existant](inventory.md)
- [Protocole de qualification](evaluation.md)
- [Manifeste et empreintes](manifest.json)
- [Statistiques détaillées](statistics.json)

## Reproduction et contrôle

Python 3.10+ avec bibliothèque standard, aucun réseau, aucun modèle, aucun lancement de PseudoCraft. Depuis ce répertoire :

```sh
python3 corpus.py build --out /tmp/synthdoc-juridique-fr-v01
python3 corpus.py check --out /tmp/synthdoc-juridique-fr-v01
python3 -m unittest -v test_corpus
```

Sous Windows, remplacer `python3` par `py -3` et fournir un répertoire de sortie neuf hors du dossier source. Le générateur écrit un TXT UTF-8 à sauts LF et un JSON par document ; il ne normalise ni les graphies ni les espaces du TXT. Les seules transformations sont la suppression du balisage et l’ajout d’un LF final si nécessaire. Les sources sont des textes originaux écrits sans aléa : la graine est `null`. Les dégradations de transcription sont écrites dans les sources, non tirées au hasard. Le manifeste fige le SHA-256 du générateur lui-même, de chaque source, de chaque TXT et de chaque vérité terrain. Le répertoire généré ne doit pas être commité.

## Annotation canonique

| Balisage dans les sources | Référence exportée |
| --- | --- |
| `[[P:personne|surface]]`, `[[O:organisation|surface]]` | Sensible, identité document-locale connue ; toutes ses graphies figurent dans `identities.forms`. |
| `[[A:p1,p2|surface]]` | Sensible (Personne), mais identité indécidable entre deux ou plusieurs personnes attestées dans le document. Aucun propriétaire de référence. |
| `[[C:_|surface]]`, `[[L:_|surface]]` | Contact ou adresse confidentiels, sans rattachement imposé. Les adresses de messagerie fictives utilisent `.example`. |
| `[[N:_|surface]]` | Témoin non sensible ciblé, à conserver. |
| `[[B:_|surface]]` | Information métier ciblée à conserver : montant, date, réserve, négation, clause, référence ou formulation significative. |
| `[[U:_|surface]]` | Sensibilité indécidable. Ne pas compter comme positif ni négatif confirmé. |

Les plages `[start,end)` sont des **octets UTF-8** du TXT livré, avec copie exacte de la surface. Les civilités sont généralement hors plage. La politique de ce corpus classe comme critiques les Personnes, les contacts et les adresses ciblés. Les organisations privées du scénario restent des positifs non critiques ; une institution publique ou un terme servant seulement de décor peut être explicitement protégé comme information métier. C'est une convention d'évaluation, pas une règle universelle de confidentialité. Les identifiants sont locaux à chaque document ; des identifiants qui se ressemblent entre fichiers ne représentent pas une coréférence. Le corpus ne prescrit pas de valeur de pseudonyme : il prescrit des regroupements, des distinctions et des graphies originales à restaurer.

La référence vise les personnes et organisations identifiables dans le scénario et les autres données explicitement balisées. Les négatifs et invariants ne sont pas exhaustifs. Une substitution hors plages connues est **non évaluée**, pas automatiquement fausse. Un homonyme n'est pas forcé à appartenir à la dernière personne mentionnée. Une vérification mécanique ne garantit pas l’exhaustivité ni la justesse sémantique de l’annotation ; il faut une relecture indépendante avant de transformer un écart en verdict produit.

## Cloisonnement

- **Développement** : seuls textes autorisés pour la conception et l’ajustement.
- **Validation** : familles différentes ; choisir et figer un candidat avant la qualification.
- **Qualification** : autres genres et familles, rédigés séparément sans résultat moteur, ni lecture du lot Codex existant. Sources et critères figés avant tout rejeu. Le lot est tenu à l’écart de l’ajustement. Une fois publié, il n’est pas à l’aveugle vis-à-vis de quiconque le consulte.
- **Régression** : quatre témoins analogues écrits à nouveau, reproduisant les types de difficulté des fuites déjà observées. Ce ne sont ni les textes historiques originaux, ni des observations de fuite sur le nouveau corpus. Le rapport antérieur reste la source de ces observations. Ne pas agréger ce lot avec la qualification.

Les familles sont définies par scénario et structure d’écriture, pas par occurrence ni par graine de tirage. Un contrôle complémentaire refuse les doublons octet pour octet et les reprises interlots où au moins 60 % des séquences normalisées de sept mots du plus petit document sont communes (chaînes et chiffres balisés neutralisés). Ce contrôle ne détecte pas les paraphrases ni toutes les parentés de structure. Le suffixe canonique d’une famille doit rester le même si une famille est renommée ou déplacée ; un changement de libellé ne crée pas une famille indépendante. Le cloisonnement des genres donne une mesure de transfert, pas un test à distributions identiques ; publier les scores par genre et par famille. Pour progresser vers 150, ajouter d’abord des familles éloignées (contentieux civil ou commercial, recours administratifs, pièces et dossiers longs) et de nouveaux textes indépendants, pas des permutations de noms. Relire le gel à deux avant d’en faire une référence de qualification obligatoire.
