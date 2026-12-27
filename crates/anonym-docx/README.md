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
| Numérotation | Libellé calculé (« Article 3 », « 2.1 », « a) »), à part du texte : départs, reprises, niveaux, `lvlOverride`, styles, `isLgl`. Ce qui n'est pas géré est signalé (`ListNumbering`). |
| Restriction de modification sans chiffrement | Document lu, signalé (`EditingProtection`). |

Refus : autre format, `.doc`, chiffré, macros, archive
abîmée ou ambiguë, DTD, `altChunk` et sous-documents, `hMerge`, champ
déséquilibré, note renvoyant à une note, dépassement de limite (voir `lib.rs`).

## Numérotation non reproduite

Aucun numéro n'est deviné. Sont signalés : les formats dépendant de la langue ou
personnalisés (`ordinalText`, `cardinalText`…), une liste sans départ déclaré,
un niveau repris après qu'un sous-niveau l'a affiché avant lui, certaines
reprises (`startOverride`) de sous-niveaux, et les listes numérotées hors du corps
(en-têtes, pieds, notes, zones de texte), dont la place dans la suite est
inconnue. Une puce n'a pas de libellé, sauf une case à cocher.

## Rendu Markdown

`render` produit le Markdown, le texte brut que lit la revue des noms et, pour
chaque passage (un libellé ou un paragraphe), sa place dans les deux. Un
remplacement est donné sur le texte brut, à l'intérieur d'un seul passage ; il
est appliqué avant l'échappement.

Hors tableau, un remplacement que l'échappement modifierait (« `ref_ab_12` »,
« 24. rue » en début de ligne, « & ») est écrit en code, qui garde ses octets.
Restent modifiés : dans un tableau, les entités (`&amp;`, `&lt;`, `&gt;`,
`&quot;`) ; partout, un remplacement contenant un retour à la ligne.
`passage_text` est l'inverse exact de l'échappement, passage par passage, sur le
Markdown **tel que produit**, pas sur une réponse remaniée.

- Titres, listes et paragraphes en Markdown échappé ; contrairement à l'export
  PDF, le texte n'est pas mis en bloc de code.
- Tableaux en HTML avec `rowspan` et `colspan`, tout le texte échappé.
- Un mot que GFM transformerait en lien (adresse, courriel) est mis en code.
- Notes en `<sup>[1]</sup>` et sections « Note 1 » : les notes Markdown ne
  fonctionnent pas depuis un tableau HTML.
- Visé : CommonMark et GFM. Un afficheur qui lie aussi les domaines nus
  (« exemple.fr ») n'est pas couvert.

## Ce qu'une IA peut changer sans prévenir

Une réponse n'est pas le Markdown produit. La restauration d'une réponse devra
reconnaître, pour chaque remplacement, ces formes en plus de la forme exacte :

| Écrit | Peut revenir |
| --- | --- |
| `` `ref_ab_12` `` | sans accents graves, ou `ref\_ab\_12` |
| `\_` `\[` `\#` `24\.` | sans la barre ; ou des barres ajoutées (`DONNEE\-PROTEGEE`) |
| `&amp;` `&lt;` `&gt;` `&quot;` | `&` `<` `>` `"` |
| `<br>` ou `\` en fin de ligne | un vrai retour à la ligne, une espace, ou rien |
| `&#32;` `&#9;` | une espace, une tabulation, ou rien |
| tableau HTML | tableau Markdown, où `\|` remplace `|` et `rowspan` disparaît |
| espace insécable, apostrophe, tiret | espace simple, `'` ou `’`, `-` |

Les deux dernières lignes changent le texte lui-même : elles ne se réparent pas
toutes, et une restauration doit signaler un remplacement qu'elle ne retrouve pas.

## Au raccordement : pas de processus confiné

La lecture est en Rust sûr (`#![forbid(unsafe_code)]` pour cette crate), sans
décodeur natif, sans image ni police interprétée, et le texte des PDF natifs est
déjà lu dans le processus. Un bac à sable séparé n'est donc pas prévu. L'appelant
doit lire dans un fil à part, avec un délai, et convertir toute panique en refus
(le profil de compilation doit rester `panic = "unwind"`). À revoir si des images
sont un jour décodées.

## Limites et mémoire

Fichier 20 Mio, partie XML 16 Mio, 64 Mio décompressés, 1 million de nœuds et
d'attributs XML, 1 Mio de texte. Pics mesurés (Linux, release, un fichier par
processus) : 330 Mio dans le pire cas construit, moins de 0,6 s ; 195 Mio pour un
document dense de 16 Mio. Sur les fichiers écrits par Word des corpus publics
(petit échantillon), `document.xml` pèse 11 fois le texte en médiane et 33 fois
au troisième quartile : 16 Mio font alors environ 500 et 170 pages de 3 000
caractères. La limite de 1 Mio de texte vaut environ 340 pages.

## Pourquoi pas `craft-docx`

Essai W0 (Craft-libs `6afe03f`) sur des documents inventés. `craft-docx` lit
correctement titres, tableaux, notes, champs et révisions, mais omet sans le dire
un élément inconnu, un `altChunk`, le glossaire, les données XML, les valeurs de
graphique, un en-tête non référencé et les replis VML ; il remet le texte supprimé
et masqué dans le texte avec un simple marquage, et accepte un paragraphe de
200 Mio. Ses limites ne sont pas réglables. Le lecteur ne reprend donc que
`craft-zip` et `craft-xml`, les couches basses du même dépôt.

## Rétablir les noms

`restore` remet les vraies valeurs dans un DOCX, sur place. La recherche est
fournie par l'appelant ; seuls les textes concernés sont épissés, le reste de
chaque partie garde ses octets. Le ZIP est réécrit (mêmes contenus
décompressés, dates à 1980). Un contenu inconnu est laissé tel quel ; une
image, un objet incorporé, un classeur, une signature ou une partie non
réécrite qui contient un faux nom sont signalés.

- La valeur prend la mise en forme du premier caractère remplacé.
- Une valeur de plusieurs lignes écrite une ligne par paragraphe est rétablie
  seule quand chaque ligne remplit un paragraphe, à la suite dans le même
  conteneur, et que la vraie valeur a autant de lignes ; sinon elle est
  demandée. Aucun paragraphe n'est créé ni supprimé.
- Une écriture ambiguë ou seulement proche n'est appliquée que sur demande.
- Après écriture, le texte est cherché de nouveau : `remaining` compte les
  faux noms encore présents et non listés dans les doutes, `conflicts` les
  remplacements abandonnés parce que les deux vues d'un paragraphe suivi ne
  s'accordent pas. La vignette est signalée à part des images.
- Le résultat est relu : textes attendus et structure inchangée, sinon rien
  n'est rendu.
