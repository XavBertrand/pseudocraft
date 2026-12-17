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

## Revue unifiée sur un seul écran

Le document sélectionnable et la carte sont deux panneaux du même brouillon.
La taille s’ajuste au clavier ou à la souris ; chaque panneau peut être
agrandi. Le focus d’une occurrence relie le marquage du texte et son groupe.
Une sélection ouvre un formulaire près de la plage, et peut être rattachée
à un alias existant, généré ou personnalisé. L’ajout reprouve l’intervalle
UTF-8 et l’absence de chevauchement côté Rust. Dans la carte, l’ajout
textuel peut associer plusieurs occurrences explicitement cochées. Une
identité peut aussi être créée par clic ou dépôt dans la colonne des alias.

Les occurrences strictement identiques ne sont repliées que si elles ont
déjà la même identité ; développer le groupe laisse toutes les occurrences
éditables séparément. La croix n’est disponible que pour les propositions
automatiques non soumises à une décision obligatoire. Elle indique que le
passage restera visible, avec réintégration ou annulation. Le contrôle
natif des plages critiques reste prioritaire, y compris si l’interface
est contournée. Les décisions et l’inspection des autres substitutions se
déplient sans quitter la revue.

Après OCR, la revue peut afficher la dernière page rendue et déjà disponible
en mémoire. Elle ne recharge pas le PDF depuis le WebView, ne rend pas les
autres pages à la demande et ne change ni l’OCR ni le worker LPAC. Les PDF
natifs sans image déjà produite restent vérifiables en texte.

## Audit : reprendre une ancienne revue ou remplacer un fichier

Les révisions SQLite scellées par DPAPI conservent les dictionnaires, pas
les occurrences, offsets, décisions, contextes OCR ni la projection
originale nécessaire pour recréer une revue. Le journal conserve les
empreintes, l’identité du fichier et, pour Markdown, une projection
**pseudonymisée** servant à la restauration ; cela ne suffit pas pour
réouvrir la carte historique. Une reprise sans analyser de nouveau
demande un instantané de revue versionné, borné et chiffré, lié à l’export
et à ses révisions. Une future édition doit vérifier les empreintes,
réconcilier explicitement les décisions avec la révision active puis créer
un nouveau brouillon. Pour un export antérieur sans instantané, seule
une nouvelle analyse de l’original est possible ; elle n’est pas une
restauration des décisions. Aucun bouton de reprise factice n’est ajouté.

Le refus d’écrasement est contrôlé jusqu’au renommage natif atomique
(`FILE_RENAME_INFO.ReplaceIfExists = 0` sous NTFS). Le journal actuel ne
sait récupérer que le cas « destination absente ou déjà égale au nouvel
artefact vérifié ». Un remplacement exige l’accord explicite lié à
l’ancien artefact vérifié, une protection contre les courses et le
remplacement d’un fichier différent, un journal de reprise de l’échange
et un statut historique compatible avec l’ancien dictionnaire. Le choix
**autre nom ou annuler** reste inchangé dans cette PR, qui ne simule pas
un écrasement par suppression préalable.

## Audit : variantes d’alias

La casse est reproduite selon la mention. Un alias complet inséré dans
une occurrence d’un seul mot peut recevoir un trait d’union ; un suffixe
distingue des sorties qui ne peuvent pas partager la même clé de
restauration exacte. Le bouton de changement d’alias préserve désormais
le choix de rattachement existant : quand celui-ci avait fourni la forme
« patronyme », cette preuve n’est plus remplacée par une forme « nom
complet ». La validation d’un alias de personne est alignée sur le
lecteur historique du dictionnaire : deux composants, les traits d’union
restent possibles à l’intérieur d’un composant.

Ne pas supprimer les suffixes ou normaliser silencieusement les clés
de restauration. Deux originaux distincts qui produisent la même
chaîne ne sont pas inversibles sans information supplémentaire. Le
traitement d’une réponse LLM qui modifie la ponctuation, la casse ou
le nombre de mots demande une stratégie explicite d’ambiguïté,
distincte de la restauration exacte de l’export.

## Requalification ciblée après l’audit de la PR #33

La base de reproduction est le candidat audité `9560f848337fd30d3ad4676ceecdd88e51cf851e`.
La campagne existante est verte contre `develop` sur 3 143 textes : 2 455
restaurations exactes, 401 exports critiques historiques inchangés. Le
[job Windows audité](https://github.com/XavBertrand/pseudocraft/actions/runs/48108344034/job/147626155027)
était vert au niveau global mais les deux scénarios WebView2 échouaient.

La reprise rejetait `HistoricalReviewConflict` quand un rattachement enregistré
visait une mention en attente recatégorisée. Le plan rétablissait correctement
la décision sur son intervalle d’origine, mais le filtre de reprise ne savait
conserver un rattachement que pour les décisions de lien ou de séparation.
La correction reconnaît la recatégorisation déjà réautorisée par le plan sur
l’intervalle exact et conserve le contrôle de compatibilité du rattachement à la
préparation de l’export. Les permissions explicites de laisser en clair ne
sont toujours pas rejouées.

Le scénario de régression a reproduit la même erreur avant correction et a
réussi après correction dans un banc local Linux (protection de test seulement,
pas DPAPI). Le contrôle historique de rattachement sans recatégorisation réussit
avant et après. La confirmation en DPAPI réelle est indépendante.

Le déplacement vers un alias préparé révélait aussi un défaut de l'affectation
manuelle : si la mention déplacée se situait avant la destination, elle pouvait
consommer la clé réversible déjà affichée pour la destination. Le garde rejetait
alors correctement la modification. L'alias explicite de la destination est
maintenant réservé dans ce seul cas, sans changer l'ordre de la projection ni
la résolution automatique. Les formes originales différentes gardent des clés
inverses distinctes. Le banc WebView2 distingue désormais le nom affiché de
l'identité et la forme exacte réellement écrite dans le Markdown.

### Preuves à relire sur le nouveau candidat exact

- Dans `windows-experimental`, le test Rust nommé
  `historical_markdown_replays_pending_recategorization_and_mapping_after_restart`
  utilise une base protégée par DPAPI native. Il vérifie l’export Markdown,
  la reprise du rattachement après réouverture du stockage, l’export d’une
  deuxième révision et la restauration indépendante des deux fichiers. L’étape
  de reproduction sur l’ancien `workspace.rs` doit avec ce même test retourner
  `HistoricalReviewConflict`. Une erreur de compilation n’est pas une preuve
  de reproduction. La copie de qualification est rétablie avant le packaging.
- Les scénarios WebView2 avec le vrai exécutable et des données synthétiques
  doivent atteindre la régénération, le déplacement simple et multiple avec
  conservation de l’alias de destination, puis la reprise après arrêt et
  relance du processus, le nouvel export et la restauration des deux versions.
  Vérifier la conclusion WebView2 explicite, pas seulement la compilation.
- Vérifier le contrôle strict et la campagne complète sur le nouveau candidat
  contre sa base `develop`. Le précédent feu vert ne couvre pas ce nouveau SHA.

Ces preuves sont distinctes : rouvrir le stockage dans un test Rust ne remplace
pas le redémarrage de l’application. Aucun changement de GLiNER, OCR,
confinement ou résolution automatique des identités ; pas d’écrasement de fichier.
