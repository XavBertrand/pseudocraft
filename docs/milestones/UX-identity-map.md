# Carte des identités : architecture et qualification

La carte est l’onglet initial lorsqu’il y a des noms ou des organisations à
examiner, pas un écran de publication supplémentaire. Les décisions de
confidentialité restent accessibles directement. Une ligne représente une occurrence (intervalle UTF-8 dans
la projection analysée), pas un nom supposé unique. Le groupe opaque est
lié à la revue native ; le pseudonyme ou une de ses formes est un libellé,
jamais une clé de rattachement. Deux homonymes peuvent donc rester distincts.
Chaque occurrence a sa courbe SVG, qui part du centre de sa ligne et
rejoint le pseudonyme du groupe. Les couleurs servent de repère, pas de
clé de rattachement. Le survol souligne un groupe et la zone de dépôt
est indiquée pour les seules catégories compatibles.

Le WebView conserve uniquement les décisions du brouillon, en mémoire. Les
rattachements proposés sont soumis comme `MappingEdit` par l’approbation
existante. Le noyau vérifie le document et son dictionnaire, les plages
actives, les catégories de personnes/organisations, l’existence du groupe
et l’ancre des groupes nouveaux. Il refuse de réattribuer les masques de
sécurité ajoutés sans décision d’identité. Les remplacements restent soumis
à l’arbitrage d’alias, aux gardes de sortie et à la vérification de restauration
existante. L’export enregistre sa propre révision, sans réécrire un export
antérieur ni son dictionnaire. Le réimport est nécessaire pour revoir un
document déjà exporté. Ni détection, ni OCR, ni LPAC/DPAPI ne changent.

- La carte réutilise le même compteur et les actions d’export et d’aperçu.
- L’ajout par recherche exacte propose des occurrences individuelles, sans
  associer automatiquement deux occurrences au même nom. La sélection du
  texte original ouvre le chemin de revue manuelle déjà validé, y compris
  les catégories autres que personne/organisation.
- La carte peut détacher une occurrence vers une identité distincte ou
  regrouper une sélection vers un alias compatible. Pour un groupe nouveau,
  l’alias final est calculé par Rust lors de l’approbation.
- Modifier ou régénérer un alias prépare explicitement le prochain export.
  Un alias saisi est borné et validé par Rust (forme, collision avec les
  données et le dictionnaire, restauration). L’alias régénéré est calculé
  pendant l’approbation ; il est visible dans l’aperçu facultatif. Rien
  n’est réécrit dans les anciennes révisions.
- La conservation volontaire en clair reste une décision explicite dans la
  revue. L’exclusion d’un faux positif dans la carte ne s’applique qu’aux
  propositions automatiques de personnes/organisations. Le garde natif
  des plages critiques reste prioritaire.
- Le contexte textuel répond au survol et au focus clavier, et s’épingle
  pour un usage tactile. La page n’est indiquée que si les offsets de page
  sont disponibles. Aucun recadrage PDF n’est approximé.

## Portée de cette première version

Pas de renommage rétroactif, pas d’image de contexte PDF ni de diffusion
des changements à d’autres documents. L’interface rend 60 occurrences à la fois et permet de filtrer
tout le document ; pas encore de mesure de latence sur WebView2 avec
plusieurs centaines d’occurrences. Un alias affiché est une proposition :
des formes exportées distinctes peuvent être nécessaires pour garantir
la restauration exacte des variantes originales.

## Preuves

Les tests desktop synthétiques contrôlent le payload de revue, la recherche
avec offsets multioctets, les modifications et leur annulation. Les tests Rust
vérifient le changement effectif d’association, les refus d’une plage ou
d’un groupe invalide, et la restauration exacte par l’ancien et le nouveau
dictionnaire. Le test Windows du bureau ajoute deux exports et une
réouverture de la base pour contrôler chaque révision réellement publiée.
Aucune pièce, valeur ou annotation RealDoc-FR n’est utilisée.

## Vérification de l’affichage compact

Cas synthétiques Chromium, un passage par taille, sans OCR ni stockage natif :
10 / 50 / 100 / 350 mentions. Le premier affichage monte à 10 / 50 / 60 / 60
lignes ; la recherche retrouve aussi la dernière occurrence hors écran. Le
rejeu a relevé 29–37 ms de la saisie à la ligne visible et 14–22 ms de la mise
au focus au surlignage du contexte, automatisation comprise. Ces ordres de
grandeur ne qualifient pas les performances sur WebView2.

Deux scénarios d’interface protègent le raccourci direct : le déplacement
dessine une courbe par occurrence et recalcule les groupes ; une valeur en
revue obligatoire ne peut pas être écartée depuis la carte et continue à
bloquer l’export direct après modification de l’alias d’une personne.
