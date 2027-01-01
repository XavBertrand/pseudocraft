# Listes de noms : sources et licences

Ces fichiers sont embarqués dans PseudoCraft à la compilation. Aucun n’est
téléchargé à l’exécution. `tools/names-lexicon/build.py` régénère les
listes dérivées à partir des sources épinglées (URL, SHA-256, date de
téléchargement : 21 décembre 2026).

## given_names.tsv

Source : **Insee, Fichier des prénoms (état civil), édition 2025**, publiée le
16 juillet 2026.
<https://www.insee.fr/fr/statistiques/fichier/8595130/prenoms-2025-nat_csv.zip>

Licence : **Licence Ouverte / Open Licence 2.0** (Etalab).
<https://www.etalab.gouv.fr/licence-ouverte-open-licence/>

Modifications : effectifs cumulés sur toutes les années et les deux sexes après
mise en minuscule et normalisation NFC ; prénoms d’effectif cumulé d’au moins
50 ; entrées techniques et initiales exclues ; civilités et particules exclues ;
ajout de la part de porteuses. L’Insee arrondit les effectifs publiés. L’Insee
n’approuve ni ne garantit cette liste dérivée.

## common_words.txt

Source : **Lexique 3.83**, New, B., Pallier, C., et al.
<http://www.lexique.org> —
<https://www.lexique.org/databases/Lexique383/Lexique383.tsv>

Référence : New, B., Pallier, C., Brysbaert, M., Ferrand, L. (2004). Lexique 2:
A new French lexical database. *Behavior Research Methods, Instruments, &
Computers*, 36 (3), 516-524.

Licence de la source **et de ce fichier dérivé** : `common_words.txt` est
distribué sous **Creative Commons Attribution - Partage dans les mêmes
conditions 4.0 International (CC BY-SA 4.0)**.
<https://creativecommons.org/licenses/by-sa/4.0/legalcode.fr>

Modifications : seules les formes orthographiques entièrement en minuscules
dont la fréquence cumulée `freqlivres + freqfilms2` atteint 1 par million sont
conservées, sans autre information ; normalisation NFC, tri, dédoublonnage. Les
auteurs de Lexique n’approuvent pas cette liste dérivée.

## function_words.txt

Source : **Lexique 3.83**, même fichier, mêmes auteurs et même référence que
ci-dessus. Ce fichier dérivé est lui aussi distribué sous **CC BY-SA 4.0**.
<https://creativecommons.org/licenses/by-sa/4.0/legalcode.fr>

Modifications : formes en un seul mot et en minuscules des classes
grammaticales fermées (articles, pronoms, prépositions, conjonctions, adjectifs
possessifs, démonstratifs, indéfinis et interrogatifs), sans seuil de fréquence
ni autre information ; normalisation NFC, tri, dédoublonnage. Les auteurs de
Lexique n’approuvent pas cette liste dérivée.

## pseudonym_surnames.txt, pseudonym_given.tsv

Noms fictifs de la revue des noms : ils remplacent les noms réels et ne
servent jamais à les reconnaître.

Sources : **Insee, Fichier des noms de famille** (naissances 1891-2000),
<https://www.insee.fr/fr/statistiques/fichier/3536630/noms2008nat_txt.zip>,
téléchargé le 23 décembre 2026 ; **Insee, Fichier des prénoms, édition 2025**
(voir `given_names.tsv`).

Licence : **Licence Ouverte / Open Licence 2.0** (Etalab). L’Insee n’approuve
ni ne garantit ces listes dérivées.

Modifications : noms les plus portés, de 4 à 11 lettres, hors mots courants,
civilités, particules, communes, départements, régions, pays, prénoms (pour les
noms de famille) et noms de personnalités évidentes ; initiale « H » écartée ;
part renforcée de noms à initiale vocalique ; accents rétablis à la main sur
des noms courants ; prénoms des naissances 1945-2005, classés féminin,
masculin ou mixte selon leur répartition ; ordre brouillé par empreinte.

## civil_titles.txt, particles.txt, legal_stoplist.txt

Listes rédigées à la main pour PseudoCraft, sans source tierce.
