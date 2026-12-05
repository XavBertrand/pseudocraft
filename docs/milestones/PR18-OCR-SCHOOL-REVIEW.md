# PR #18 : revue OCR, texte natif et structure des bulletins

Référence avant modification : `e7066d924cfc77a6c9b5f7d05c1fb07accca0b97`.
Les tests publics emploient uniquement des données synthétiques. Aucun PDF
fourni par l’utilisateur, texte issu de ces PDF, ni poids de modèle n’est
ajouté à la PR, à la CI ou aux artefacts.

## Résumé

- Un clic sur **Pseudonymiser le document** accepte la transcription proposée et
  les corrections éventuelles. Il ne valide pas les substitutions et ne déclenche
  pas l’export. Les onglets **Comparaison** et **Détails et options** séparent la
  tâche de lecture des réglages. Le bouton principal reste accessible et la zone
  de dépôt cède la place au document.
- Les échecs techniques localisés (rendu absent, OCR indisponible, budget ou
  couverture explicitement non satisfaite) ne deviennent pas des succès : la
  page à traiter est indiquée. Elle doit être corrigée si elle est visible,
  ou écartée explicitement. Les passages détectés mais illisibles sont marqués
  dans le texte, sans obligation de confirmer chaque page.
- PDFium ouvre et rend toujours dans le worker LPAC. Les profils déjà vérifiés
  par PDFCraft peuvent ajouter une preuve de texte natif sur la même version
  des octets. L’OCR cible alors une région raster prouvée disjointe, ou est
  évité sur une page entièrement native. Une égalité approximative des
  dimensions, une superposition ou un profil non reconnu ne suffisent pas.
- Pseudonymisation : nouveaux champs scolaires à libellés explicites, notamment
  identifiant élève/INE (valeur factice extérieure au format), adresse postale,
  établissement et variantes corroborées de noms. Les homonymes restent
  distincts ou sont soumis à une décision. Pas de rapprochement flou.

## Causes isolées

| Symptôme | Localisation et vérification |
| --- | --- |
| OCR sur un PDF natif avec images | L’import impose une preuve native PDFCraft à l’échelle de tout le document. Un profil de page refusé envoie le PDF vers le parcours OCR de secours. Avant cette modification, le worker Windows ne renvoyait au parcours utilisateur que l’inventaire et les pixels et le secours faisait un OCR pleine page. Le refus n’est donc pas une preuve d’absence de texte. |
| Colonnes mélangées | Le pipeline OCR ordonne des blocs géométriques et propose parfois des cellules. La projection destinée à la revue était une suite de lignes ; les séparations de cellules vérifiées pouvaient disparaître dès cet aplatissement. La projection native prouvée conserve maintenant ses séparateurs et offsets. Les candidats de tableaux OCR restent des hypothèses. |
| Sortie PDF plate | L’exporteur reprend le texte accepté et pseudonymisé dans un PDF neuf, avec repli des lignes. Il ne reçoit pas une structure de tableau validée. Des séparateurs textuels conservés ne sont pas un tableau visuel dans le PDF généré. La perte d’associations peut donc intervenir avant, puis à l’export. |
| Incohérences d’identité et omissions | L’OCR ou l’ordre de lecture peuvent d’abord supprimer les indices utiles à GLiNER. Même avec du texte exact, le moteur n’interprétait pas certains libellés ni certaines variantes de nom. Le nouveau test sans modèle isole ce second problème. Sans projection de provenance et revue d’origine, on ne peut pas attribuer chaque omission de l’export privé à un seul étage. |
| Âge incohérent | Le décalage d’un même nombre de jours conserve l’écart en jours uniquement si les deux dates sont traitées, pas forcément l’âge révolu. Une date de référence non reconnue rompt même cette première garantie. Il n’est pas sûr de recalculer tous les nombres suivis de « ans » à partir d’une naissance supposée. |

## Mesures et portée

| Vérification | Avant | Candidat |
| --- | --- | --- |
| Accès à la revue d’entités sur 12 pages OCR admissibles, sans correction | 12 validations + 11 changements de page + 1 clic d’action | 1 clic, 0 navigation. Test frontend, pas une mesure de temps Windows. |
| Contrôle natif et jumeau avec logos, trois pages chacun | Le profil natif refuse le jumeau décoré | Le plan hybride préserve le texte natif des trois pages, identique au témoin octet pour octet ; 27/27 associations géométriques de cellules natives, test Rust. Le recadrage OCR vise les logos de 42 × 42 pt, et non la page de 600 × 800 pt. Ces cellules ne sont pas qualifiées en sortie PDF. |
| Annexe synthétique réellement mixte | La voie Windows de secours fait un OCR pleine page | 2/2 ancres natives conservées par le plan, OCR ciblé prévu pour les quatre lignes réellement raster. Le test du plan ne mesure pas leur reconnaissance sur Windows. |
| Détection déterministe du texte synthétique à champs scolaires, modèle neutralisé | 0/9 champs cibles | 9/9, zéro contrôle remplacé, zéro décision sur ce cas, restauration exacte. Le test de deux homonymes conserve une décision. Ce n’est pas un taux de détection GLiNER. |

Avec le véritable GLiNER de la release épinglée et ONNX Runtime 1.24.3 CPU,
le même texte scolaire synthétique donne **4/9 → 9/9** champs complets et
**0/3 → 3/3** rapprochements de variantes, une proposition hors cibles
inchangée, zéro décision manuelle et une restauration exacte. Sur cinq
passages à chaud, la médiane observée est 198,3 → 194,6 ms et le maximum
249,8 → 279,9 ms : ce petit échantillon ne qualifie pas le p95 ni Windows.
Relancer avec `cargo run --locked --release -p anonym-core --features native
--example school_fields_metrics -- MODEL_DIR ONNX_RUNTIME` sur les deux
révisions avec le même exemple et le même texte synthétique, en recompilant
séparément. Sur le corpus M4E gelé A/B, les résultats GLiNER sont identiques :
367/80 substitutions, 22/3 décisions, aucun résidu sur les 253 points de code
annotés ni faux positif sur les huit contre-exemples, restauration exacte.

L’ancien lecteur de compatibilité Linux lisait les 47 lignes natives du jumeau
mais ajoutait trois lignes parasites sur les trois logos. Il restituait les deux
ancres natives et les quatre ancres raster de l’annexe mixte chacune une seule
fois. Ce témoin démontre un potentiel et un risque de faux positifs ; il ne
mesure ni le pipeline Windows avant/après, ni le temps de son worker.

Le lecteur Linux actuel a reproduit ces mêmes résultats avec les modèles
OCR épinglés : 47/47 lignes natives du jumeau, trois lignes parasites
sur les logos, 27/27 positions de cellules dans le candidat de mise en page,
2/2 ancres natives et 4/4 raster sur l’annexe. Temps observés sur un seul
passage : 358 ms (natif), 710 ms (logos), 411 ms (annexe), initialisation
comprise. Le chemin de compatibilité Linux n’est pas le chemin LPAC Windows.

Sur le bulletin de reproduction, contrôlé séparément en mémoire, le refus
natif est `UnsupportedProfile` dès la première page et le code d’import
bascule bien vers l’OCR. Deux extracteurs indépendants lisent du texte natif sur
toutes les pages ; leurs inventaires de mots par page concordent. Cela ne
valide pas l’ordre de lecture et ne vérifie pas l’absence de données
personnelles résiduelles. L’export ne reconstitue pas ses colonnes. Le profil de
fusion strict ne produit toujours pas de preuve native sur ce bulletin. La voie
OCR de secours reste utilisée : ce document n’est pas corrigé par ce jalon.

## Étapes nécessaires avant de déclarer les tableaux et les âges résolus

1. Qualifier dans LPAC un inventaire PDFium borné de glyphes visibles et de
   régions raster, en réutilisant le code expérimental existant. Valider
   côté broker le schéma fermé et le compte de pages, les dimensions, le
   budget de données, la géométrie, les conflits et le rattachement au
   même instantané. Vérifier sur synthétiques le texte invisible, les régions
   multiples, les superpositions et les collisions géométriques. Aucun
   changement de réseau, d’ACL, de handles ou de chemin de secours.
2. Relier cette structure à la projection canonique : bloc, ligne et cellule,
   géométrie, ordre de lecture, provenance, état de couverture et plages UTF-8.
   Séparer ligne de tableau, paragraphe et zone inconnue. Une correction qui
   ne peut pas être reportée dans la grille fait revenir la zone à un statut
   non vérifié, au lieu de deviner.
3. Dessiner uniquement le texte déjà pseudonymisé dans un document neuf.
   Utiliser une présentation tabulaire seulement pour une grille prouvée ou
   validée, sinon conserver une présentation lisible et signaler la limite.
   Vérifier par extraction indépendante la fidélité des cellules et la
   restauration exacte sous le même dictionnaire, sans reprendre d’objets PDF
   originaux. Les titres, listes et paragraphes deviennent des blocs au lieu
   d’être inférés une deuxième fois par l’exporteur.
4. Traiter l’âge comme une relation : paire naissance/date de référence
   explicites et attribuées à une même personne, âge d’origine vérifié, puis
   vérification après pseudonymisation. Si un décalage de dossier déjà
   enregistré est incompatible, remonter le conflit plutôt que toucher à
   une révision existante ou réécrire silencieusement l’âge.

Validation locale : 54 tests frontend, build TypeScript/Vite, 179 tests Rust
Linux headless (`pdf-compat-research`) et Clippy strict sur le même périmètre.
Validation native Tauri Windows et essais interactifs sur le poste cible non
établis par ces tests.

Les PDF synthétiques sont générés hors du dépôt à partir des scripts publiés ;
les tests Rust de géométrie les construisent en mémoire.

Le gel des binaires publics et le maintien de la PR en brouillon ne changent pas.
