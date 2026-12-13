# Corpus d’acceptation produit — français juridique fictif

Corpus distinct de `legal-fr-synth`. Les documents n’ont été dérivés ni de dossiers réels, ni d’une prédiction PseudoCraft. Les noms et les organismes ont été inventés pour ces dossiers ; tout contact est en `.example` et le numéro de carte est un numéro de test. Aucune entrée utilisateur ni connexion réseau n’est nécessaire.

| Dossier | Genre | Pages A4 | Mots | Mentions sensibles | Cas à préserver signalés |
| --- | --- | ---: | ---: | ---: | ---: |
| ACC-01 | Conclusions prud’homales | 24 | 5 255 | 58 | 89 |
| ACC-02 | Conclusions d’appel, organisation familiale | 22 | 4 601 | 50 | 121 |
| ACC-03 | Conclusions après expertise commerciale | 22 | 4 560 | 52 | 71 |
| ACC-04 | Procès-verbal d’entretien | 3 | 218 | 6 | 10 |
| ACC-05 | Convention de représentation avec facturation | 3 | 231 | 8 | 8 |
| ACC-06 | Recours gracieux | 3 | 226 | 7 | 5 |

Les trois dossiers longs comportent chacun une identité répétée à plus de 20 000 octets d’écart. Des cas incluent des civilités, des initiales, des variantes de nom, un nom inversé, des noms complets d’orthographe strictement identique pour deux personnes, et une mention non attribuable de façon certaine mais toujours sensible. Les dates, montants, codes départementaux, références juridiques et noms communs de personnes restent en clair.

## Reproduire et vérifier

```sh
python3 benchmarks/legal-fr-acceptance/corpus.py build --out target/legal-fr-acceptance
python3 benchmarks/legal-fr-acceptance/corpus.py check --out target/legal-fr-acceptance
python3 -m unittest discover -s benchmarks/legal-fr-acceptance -p test_corpus.py
```

Utiliser un dossier de sortie neuf. La commande `check` exige l’égalité octet à octet des fichiers avec leur version générée et scellée ; le manifeste contient les empreintes des sources, annotations TXT et PDF. Il n’y a pas de tirage aléatoire. La commande `seal` fait partie de l’édition du corpus ; ne pas la lancer pour faire passer une qualification.

## Contrat des annotations

Chaque document a un TXT UTF-8 canonique en LF, un JSON et son rendu PDF A4 à couche texte native. Chaque annotation porte ses bornes semi-ouvertes en octets UTF-8 (`start`, `end`) dans le **TXT canonique**, son texte `surface`, une catégorie, un statut et le caractère critique. `identity` désigne une identité locale au document ; `possible_identities` référence plusieurs propriétaires plausibles sans trancher. Les civilités sont du contexte, exclues de la plage de référence nominative. Les champs `pages` repèrent les folios dans le TXT mais n’introduisent aucun caractère de contrôle.

L’exhaustivité est un contrat de construction **de ce seul corpus** : toutes les données désignées comme sensibles sont balisées dans les sources, et le texte non balisé est à préserver. Les annotations `preserve` explicites ciblent les perturbateurs, elles ne sont pas la liste exhaustive du texte à préserver. Cela permet d’évaluer une détection inattendue comme faux positif au lieu de neutraliser un départ à l’export sous prétexte d’oracle incomplet. Les scénarios doivent toujours emprunter les décisions et les gardes réellement autorisés par le produit ; l’oracle n’est pas une autorisation de les contourner.

Les PDF rendent de vraies pages. L’extraction du texte d’un PDF peut transformer les espacements ou les retours à la ligne : ses positions ne sont **pas** celles de l’oracle TXT. Qualifier la détection et la restauration exacte sur le TXT canonique et ne rapporter un résultat PDF annoté qu’après avoir vérifié une projection et remappé ses plages.

## Limites

Petit corpus fini et destiné aux contrôles de produit, non à une estimation statistique de tous les dossiers français. Les documents longs ont une mise en page sobre et des passages de commentaire procédural de forme récurrente. Les PDF sont natifs, pas des scans. Aucun résultat de cette suite ne valide l’OCR ou ne permet de traiter des conclusions confidentielles hors de l’environnement du cabinet.
