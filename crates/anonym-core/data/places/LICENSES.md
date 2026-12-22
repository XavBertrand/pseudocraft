# Listes de lieux : source et licence

Fichiers embarqués à la compilation, sans téléchargement à l’exécution.
`tools/places-lexicon/build.py` régénère les quatre listes à partir des fichiers
épinglés (URL, SHA-256, téléchargement le 22 décembre 2026).

Source : **Insee, Code officiel géographique au 1er janvier 2026**.
<https://www.insee.fr/fr/information/8740222>

Licence : **Licence Ouverte / Open Licence 2.0** (Etalab).

Les anciennes régions (avant les fusions de 2016), ajoutées à `regions.txt`,
viennent du **Code officiel géographique au 1er janvier 2015** (Insee, même
statut de réutilisation des données publiques de l'Insee).
<https://www.etalab.gouv.fr/licence-ouverte-open-licence/>

Modifications : seuls les libellés sont conservés (et le code pour les
départements), en minuscules et normalisés NFC ; communes de type `COM`
seulement ; tri et dédoublonnage. L’Insee n’approuve ni ne garantit ces listes
dérivées.

- `abbreviations.tsv`, `institutions.txt`, `public_numbers.txt` : listes rédigées à la main pour PseudoCraft, sans source tierce.
