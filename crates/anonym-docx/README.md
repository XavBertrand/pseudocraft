# anonym-docx

Lecteur DOCX borné : octets → blocs ordonnés (titre, paragraphe, liste, tableau,
zone de texte, note, en-tête, pied) et avertissements typés. Ni fichier, ni
réseau, ni base, ni interface. Il n'est raccordé à aucun parcours : DOCX reste
refusé par l'application.

## Contrôle de couverture

Chaque nœud de texte non blanc de chaque partie XML est soit repris dans un bloc,
soit compté dans un avertissement, une seule fois. Sinon la lecture échoue
(`Uncovered`). Le contrôle porte sur les **nœuds de texte**. Ne sont pas comptés :

- le texte porté par des attributs (texte alternatif, instruction de `fldSimple`,
  adresses de liens, auteurs de révisions, noms de signets et de formes,
  libellés de numérotation, WordArt) : il n'est jamais copié ; les cas visibles
  ou sensibles ont un avertissement compté en occurrences ;
- le contenu binaire (images, objets incorporés, polices), jamais décompressé ;
- les commentaires XML et les octets hors du répertoire ZIP.

## Règles

| Contenu | Sort |
| --- | --- |
| Suivi des modifications | Texte final. Supprimé et « déplacé depuis » exclus ; une marque de paragraphe supprimée recolle les deux moitiés. |
| Notes | Celles que le corps appelle, une fois, après le corps. Les marques sont à part du texte. Orphelines exclues. |
| En-têtes et pieds | Ceux qu'une section désigne (même inactifs), sans doublon exact. Les autres sont exclus. |
| Texte masqué | Exclu (format direct, styles, défaut du document, ligne ou forme masquée). |
| Commentaires, images, texte alternatif, graphiques, SmartArt, équations | Exclus, signalés. |
| Champs | Résultat enregistré repris, instruction exclue. Un champ sans résultat est signalé. |
| Zones de texte | Après le paragraphe d'ancrage ; la copie de repli VML n'est pas répétée. |
| Tableaux | Colonne de grille de chaque cellule conservée ; fusions en `column_span` et `row_span`. |
| Numérotation | Niveau et caractère ordonné seulement ; le libellé calculé par Word (« Article 3 ») n'est **pas** reproduit (`ListNumbering`). |

Refus : autre format, `.doc`, chiffré, macros, protection appliquée, archive
abîmée ou ambiguë, DTD, `altChunk` et sous-documents, `hMerge`, champ
déséquilibré, note renvoyant à une note, dépassement de limite (voir `lib.rs`).

## Pourquoi pas `craft-docx`

Essai W0 (Craft-libs `6afe03f`) sur des documents inventés. `craft-docx` lit
correctement titres, tableaux, notes, champs et révisions, mais omet sans le dire
un élément inconnu, un `altChunk`, le glossaire, les données XML, les valeurs de
graphique, un en-tête non référencé et les replis VML ; il remet le texte supprimé
et masqué dans le texte avec un simple marquage, et accepte un paragraphe de
200 Mio. Ses limites ne sont pas réglables. Le lecteur ne reprend donc que
`craft-zip` et `craft-xml`, les couches basses du même dépôt.
