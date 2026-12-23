# Formats et niveaux de support

**État du produit au 1er décembre 2026.** Le seul format du backend réel est TXT. Le [gate Windows M4](milestones/M4-tasks.md) reste ouvert pour la qualification de la distribution. Le mock synthétique peut simuler des formats supplémentaires. Les profils suivants sont des objectifs à qualifier indépendamment.

| Profil | Capacité actuelle et jalon | Couverture minimale proposée | Contenu à traiter, supprimer ou refuser |
| --- | --- | --- | --- |
| TXT UTF-8 | Import, revue, export TXT, restauration réelle en mémoire. M4 puis équivalence C03. | UTF-8 valide, BOM, CRLF, 1 MiB, préservation de l’original, mapping exact et révision du dossier. | Encodages non pris en charge, chemins non autorisés, entrées surdimensionnées et échecs d’inférence. |
| PDF natif → TXT | C04, futur. | Pages de texte natif, ordre, glyphes, rotations, Unicode et export TXT UTF-8. | Pages exigeant OCR hors C06. Déclarer pertes de mise en page, champs, liens, métadonnées et objets omis. |
| PDF scanné/mixte → TXT | C06, futur. | OCR français, couches invisibles, régions raster, rapprochement sans doublons, ordre des pages. | Signaler régions illisibles et refuser si la couverture obligatoire manque. |
| PDF → PDF | C07–C08, futur. | Rédaction native suivie de réécriture complète ou reconstruction déclarée à partir de pixels nettoyés. Tester texte, rendu et correspondances. | Métadonnées, anciennes xref, calques, formulaires, scripts, annotations, XObjects, masques, pièces jointes, fontes et objets partagés. Protection/signatures reportées. |
| DOCX → DOCX | C09, futur. | Paragraphes, tableaux, runs, en-têtes et pieds validés. Choix explicite pour notes, dessins et texte alternatif. | Révisions, commentaires, champs et caches, signets, XML custom, propriétés, modèles distants et médias. Ouvrir Word sans réparation. |
| XLSX → XLSX | C10, futur. | Cellules, chaînes inline et partagées/riches, styles, feuilles et visibilité. Cloner/remapper les chaînes dont les usages diffèrent. | Feuilles/lignes/colonnes masquées, commentaires, plages nommées, formules et caches, graphiques et pivots, connexions, macros et objets. Ouvrir Excel sans réparation. |
| PPTX → PPTX | C11, futur. | Runs dans zones de texte et formes, tableaux, diapositives et notes sous profil. | Slides masquées, dispositions, masters/masques, commentaires, formes, alt text, SmartArt, graphiques, médias, embeddings et miniatures. Ouvrir PowerPoint sans réparation. |
| Images et médias Office | C12 pour images Office, C16 pour documents image autonomes. | Formats ciblés, OCR, pixels pseudonymisés, recompression sans résidus, relations multiples. | Refuser codecs, trames, pistes ou transformations hors profil. |
| DOC/XLS/PPT, ODT/ODS, CSV/RTF/Markdown/HTML, autres | C16 ou ultérieur. | Une qualification par format et sens de conversion. | Actifs, effets externes, profils chiffrés et variantes historiques ont des gates dédiés. |

## Dictionnaire des noms (expérimental)

Variante de construction distincte (`names-dictionary`, processeur uniquement),
non qualifiée pour la production. Elle détecte avec GLiNER2.5 C11, réunit les
noms, lieux, organismes, numéros et dates de naissance dans une carte à revoir,
puis exporte et restaure localement.

Limites connues :

- **TXT seulement.** Les autres formats sont refusés sur cette voie.
- **Homonymes confondus** : deux personnes au même nom ou prénom reçoivent le
  même pseudonyme.
- **Organisme sans mot de type** (société, association, cabinet…) : il est
  signalé, pas remplacé d’office. Un nom coupé par plus d’un retour à la ligne
  peut ne pas être reconnu.
- **Date sans mot de naissance** : elle reste en clair et figure dans la liste
  des valeurs gardées, où l’utilisateur peut la faire remplacer. Les dates
  incomplètes restent également en clair et listées.
- **Exports successifs d’un même dossier** : un pseudonyme attribué plus tard
  peut coïncider avec un texte laissé en clair dans un export antérieur. La
  restauration de cet ancien export avec le dictionnaire courant le
  transformerait alors. Vérifiez le texte restauré.
- **La détection peut manquer une information.** La relecture du document
  pseudonymisé reste nécessaire avant toute transmission.

L’ancienne revue « hybride CP4 » a été retirée. Un dossier qu’elle a créé
s’ouvre et se restaure toujours ; un réglage qui la désignait revient au
détecteur par défaut.

Une version n’annonce que les opérations, profils et limites validés sur le package proposé. La cible historique TXT + DOCX + XLSX + PPTX demeure le minimum de la première release multiformat. La roadmap place PDF en tête et l’ajoute à cette qualification. Une distribution de validation TXT ou PDF ne constitue pas cette release.
