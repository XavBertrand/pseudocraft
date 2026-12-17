# Modifier les mappings depuis l’historique

Les nouveaux exports effectués depuis la revue enregistrent l’état nécessaire
pour rouvrir le même écran, sans relancer la lecture du PDF, l’OCR ni la
détection des entités. Dans **Documents**, choisir **Modifier les mappings**.
Les anciens exports sans instantané restent restaurables par leur dictionnaire
historique ; une nouvelle analyse requiert de réimporter la source. Aucun
instantané n’est reconstruit rétroactivement. Les brouillons avant export
restent en mémoire : fermer ou annuler une revue non exportée ne crée pas
d’entrée dans l’historique.

## Reprise et sécurité

- La projection UTF-8 acceptée (BOM éventuel compris), son empreinte, les
  détections d’origine et leurs intervalles, l’évidence PDF disponible, les
  ajouts/exclusions, les choix, les modifications d’alias et les intervalles
  exacts des substitutions sont conservés dans l’instantané local. Le
  dictionnaire de la révision productrice conserve les pseudonymes. Aucune
  image source n’est stockée : le contexte disponible est le texte accepté.
- SQLite v3 crée une table séparée, sans toucher aux lignes existantes. L’état
  est scellé par DPAPI utilisateur dans une enveloppe v1, bornée et vérifiée ;
  la ligne est ajoutée dans la même transaction que le journal et la révision
  productrice, et supprimée avec l’entrée de dossier. Le stockage contient donc
  davantage de données confidentielles qu’avant, jamais en clair dans SQLite,
  dans la console, ni dans les journaux. L’historique ne déchiffre un instantané
  qu’à la demande ; un instantané illisible n’empêche pas la restauration de
  l’export antérieur. Si le seul problème est le dépassement du budget de
  sauvegarde de la revue (2 Mio d’éditions sérialisées, 63 Mio d’enveloppe
  claire ou 64 Mio après scellement), l’export garde ses contrôles habituels
  et l’historique explique explicitement pourquoi il ne peut pas rouvrir
  la revue. Un échec de protection, de validation ou d’écriture ne devient
  jamais un export accepté sans instantané.
- Le serveur vérifie le dossier, l’identifiant d’export, la révision productrice
  et la révision d’inspection, les empreintes de la source, de la projection et
  de l’export, ainsi que les intervalles réutilisés. Il délivre un nouveau jeton
  et prépare les validations de revue avec la révision active, sans remettre
  l’ancien dictionnaire en tête. Les groupes sont rapprochés sur leur identité,
  non sur un index d’affichage. Lorsqu’une mention exigeait une décision,
  un rattachement ou une séparation peut être repris uniquement si la
  décision redevient valide pour le même intervalle dans la nouvelle revue.
  La propagation exacte d’une valeur non identitaire (par exemple une ville
  répétée) reste attachée uniquement à la même valeur normalisée du texte.
  Un intervalle historique invalide est signalé comme donnée protégée
  illisible, et non comme erreur de sélection manuelle. Une association qui ne peut pas être transposée
  sûrement demande de réimporter le document. Une autorisation de laisser une
  donnée en clair doit être redonnée avant un nouvel export.
- La revue peut s’ouvrir sans le fichier original, mais le mécanisme de preuve de
  l’original reste obligatoire pour prévisualiser et exporter. S’il manque ou a
  changé, remettre le fichier d’origine n’est pas garanti suffisant : son
  identité native doit également correspondre. L’ancien export n’est jamais
  modifié. Choisir un autre nom en cas de collision.

## Valeurs affichées dans la carte

La carte native relit à blanc le plan d'export via Rust avec les mêmes
réglages et gardes que l'approbation. Elle n'écrit ni export, ni dictionnaire,
ni instantané. Les valeurs sont extraites par intervalle UTF-8 du texte
effectivement réécrit, et non du plan indicatif de détection. Les décisions
encore ouvertes ne reçoivent pas de valeur active : la simulation ne décide
pas à la place de l'utilisateur. L'export direct conserve son prérequis de
décisions explicites ; le chemin d'aperçu et ses contrôles restent distincts.

L'approbation vérifie une empreinte éphémère des valeurs et du texte produits.
Si le résultat diffère, elle renvoie la carte actualisée, sans ouvrir de
dialogue de destination ni modifier le dossier. L'export utilise ensuite
la vérification existante de l'empreinte d'aperçu et la révision productrice.
Les valeurs typées critiques sont calculées par le moteur, sans édition
libre dans React. Les faux positifs que Rust autorise à écarter restent
réintégrables ; les pseudonymes d'identité restent modifiables.

Le retrait de l'historique est accessible à côté de « Copier le fichier ».
Il modifie seulement la visibilité de l'export, sans effacer le fichier
ou son dictionnaire.

## Correction des identités directement dans la carte

Le nom original est le libellé principal. Le pseudonyme n'est pas utilisé
comme nom réel ; une correction du nom canonique est une métadonnée locale
de la revue et ne modifie ni la substitution, ni les anciens exports.
Une recherche accent-insensible couvre toutes les identités compatibles
connues de la revue, pas seulement les suggestions de la mention. Ctrl/⌘
permet la sélection de plusieurs mentions ou de plusieurs groupes, puis
« Regrouper » applique le même rattachement à la sélection. La revue
ne fait plus défiler les questions automatiquement. Un choix n'est confirmé
par l'application native qu'après vérification du plan courant dans Rust.

Les personnes, organisations et lieux peuvent être rattachés, séparés ou
regroupés. Les adresses peuvent être recatégorisées si l'occurrence est
éligible. Les dates, identifiants et autres valeurs à format spécifique
conservent leurs traitements et leurs décisions obligatoires. La fusion
des fragments d'un nom est différente d'un regroupement d'identités :
Rust vérifie les fragments, les offsets UTF-8 et les séparateurs, et refuse
d'absorber une autre mention, un mot, une colonne ou un retour à la ligne.
« Séparer les fragments » retire la fusion sans effacer le texte source.
En cas de doute entre deux homonymes, le contexte de chaque occurrence
reste visible ; aucun regroupement n'est appliqué implicitement.

Un lien est une substitution d'export. Le produit ne stocke pas de liens
contextuels indépendants : on conserve une expression générique (« son
père », une fonction) en la laissant dans le texte sans la rattacher.
Le format de l'instantané existant accepte les nouveaux champs facultatifs.
Aucune modification de GLiNER, de l'OCR, ni des gardes de sortie.
