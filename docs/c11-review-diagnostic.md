# C11: revue groupée et diagnostic local

Base de comparaison : `d0ea6dcc924715f032ad3b1c06cc0aa1dff85310`
sur `research/pr57-gliner25-c11-local`. Les poids C11 et N0, les
54 requêtes et les seuils neuronaux ne changent pas. Le choix du modèle
reste explicite, N0 par défaut.

## Essai Windows

Depuis le dépôt WSL, sur la branche C11 :
`git pull --ff-only && bash scripts/build-portable-windows-from-wsl.sh`.
Un pack C11 déjà installé et qualifié n'a pas besoin d'être régénéré.
Sous Windows, sélectionner le profil S2 expérimental et le modèle choisi,
puis lancer une **nouvelle** analyse (pas une réouverture de la revue
historique). Comparer les modèles à historique identique.

Dans la carte d'identités, une proposition plausible est visible près de
ses occurrences, pas dans un panneau supplémentaire. Ouvrir ses contextes,
retirer une occurrence et confirmer le sous-ensemble correct. La
préparation d'un alias ne résout rien ; la confirmation revalide le token,
la révision, le sous-ensemble et les vetos dans Rust. Les membres retirés
restent en revue. Les cas de graphie courte restent à sélection explicite ;
une contradiction globale n'est pas résolue par un clic de plus.

**Diagnostic local de la revue → Enregistrer le diagnostic JSON** produit
uniquement des compteurs : labels fixes et dispositions Rust, lignes
initiales de revue, propositions et union de leurs membres. Pour C11, inclut
aussi les compteurs d'hypothèses nominales effectivement émises avant S2,
les dédoublonnages et les projections exactes. Le registre de diagnostic
de C11 est borné, reste en mémoire et ne change ni le plan ni le coffre.
Le fichier n'inclut ni texte, ni nom, ni valeur, ni chemin, ni offset, ni
empreinte d'un mot. L'action est explicite et ne remplace jamais un fichier.
Les compteurs sont des agrégats locaux ; vérifier leur pertinence avant
tout partage.

Pour auditer une occurrence, cocher **Inclure la trace détaillée locale**
avant d’enregistrer. L’option est décochée par défaut à chaque nouvelle
revue. Le fichier détaillé reste confidentiel et local, même en l’absence
de textes, alias, chemins, identifiants de dossier ou de révision. Partager
seulement les agrégats si nécessaire.

La trace détaillée relie les stages par identifiants de géométrie propres
à l’instantané, en octets UTF-8. Elle conserve les observations C11
retenues par le registre avant S2, leurs fenêtres et leur relation exacte
de projection, les lignes initiales, candidats et groupes, puis les choix
et protections de l’aperçu validé lorsqu’il existe. Les ajouts du garde
d’export ont une géométrie et une ancre représentative ; cette dernière
atteste une clé de recherche, pas une attribution d’identité. Les
recouvrements non exacts sont des relations géométriques, pas une preuve
d’une reconstruction causale. Enregistrer de nouveau après validation
de l’aperçu, **avant** de publier, pour inclure ces lignes. La trace ne
prouve ni publication ni restauration. Les listes sont bornées et les
totaux/indicateurs de limite permettent d’identifier la troncature,
indépendamment des protections et de l’export réel.

Dans le schéma détaillé 2, un choix `link` indique séparément la position
locale dans la ligne (`chosen_candidate_index`, à partir de zéro) et
l’identifiant du candidat dans le plan Rust validé (`chosen_candidate_id`).
Le rapprochement se fait par `review_row_id`, puis par `candidate_index`
et `candidate_id` dans les candidats initiaux de cette ligne. Si le plafond
de la liste masque un candidat, l’identifiant du choix reste celui du plan
complet. Dans le schéma détaillé 1, le champ `chosen_candidate_id` désignait
en réalité la position. Le schéma agrégé reste inchangé.

Pour certaines propositions avec civilité et patronyme, la trace détaillée
conserve des compteurs et indicateurs de compatibilité documentaire.
Ils décrivent les candidats observés, pas une liste exhaustive de titulaires,
et ne prouvent ni attribution ni regroupement confirmé.

## Ce que les compteurs ne disent pas

Les 496 lignes de revue du pilote ont été rapportées à l'état initial et
les 546 masques comptés dans un export sont une autre population. Sans
trace appariée, on ne peut pas attribuer leur écart aux ajouts du garde
d'export. Le JSON agrégé v1 est un instantané **avant les actions de revue** :
il ne mesure ni les gestes, ni les ajouts de sécurité à l'export. Le mode
détaillé peut comparer les protections avant publication, mais ne relève
pas les gestes ni la causalité exacte de toutes les reconstructions. N0 ne possède pas
le registre brut C11 : champ absent, pas zéro.

La reconstruction C11 ne réduit une plage trop large que si des noms
internes exacts et une grammaire fermée suffisent à rendre compte de la
séparation. Elle ne recompose pas toutes les paires prénom/patronyme
disjointes. Un faux courriel de forme incohérente reste sous protection
neutre obligatoire. Le contrôle final des vrais résidus conserve ses
protections ; une civilité ou un rôle reconnu n'est pas une nouvelle
preuve autonome d'identité.

## Reproduire les témoins fictifs

- Rust sans modèle :
  `cargo test --locked -p anonym-core --features nemo-c11,nemo-replay,identity-diagnostics --lib`.
- Frontend :
  `cd apps/desktop && npm ci && npm test && npm run build`.
- Windows, avec les prérequis Tauri de la branche :
  `cargo test --locked -p anonymapp --features s2-portable exact_group_confirmation_uses_scoped_members_and_restores_after_reopening`.
  Ce témoin natif couvre préparation non autorisante, validation, export,
  puis réouverture des diagnostics et restauration dans un nouveau
  processus avec DPAPI. Il injecte des observations fictives ; pas de
  modèle ni de document de client. Il ne conduit pas l’interface WebView2.
  Refaire en WebView2 réel avant une qualification produit : 1366×768 et 1920×1080, retrait, annulation, tentative
  périmée, export, redémarrage et restauration octet par octet.

Pour l'essai apparié local, conserver séparément : occurrences de revue,
groupements reçus/affichés/confirmés, corrections et gestes, faux positifs
et noms scindés, masques résiduels réellement exportés, durée et
restauration exacte. Le rapport d'un essai ne doit contenir que des totaux
et des témoins fictifs. Sans vérification réelle, n'annoncer ni gain
utilisateur, ni qualification M7 ou WebView2. Ne pas ouvrir VAL/TEST.

## Réouverture d’une revue

Les diagnostics distinguent `evidence_status.review_origin` (`initial` ou
`reopened`) et la disponibilité de chaque étape. Une revue réouverte utilise
le texte scellé d’origine, les preuves fonctionnelles conservées et le
dictionnaire courant. Elle ne relance ni GLiNER ni l’OCR. Les propositions
sont recalculées ; ce n’est pas un rejeu historique bit à bit de l’interface
si le dictionnaire a évolué.

Le coffre conserve, dans le même instantané protégé, les dispositions
produit, les liens familiaux effectivement utilisés et les hypothèses
nominales fonctionnelles C11, sous les limites du format. La trace C11 avant
projection (fenêtres, registre détaillé et événements de reconstruction)
reste en mémoire par choix de stockage. Lorsqu’elle a existé et que le
marqueur tient dans le coffre, sa réouverture est indiquée comme
`omitted_on_reopen`. En mémoire, `retained_subset` indique que des lignes
ou événements ont dépassé le plafond diagnostique, indépendamment de la
disponibilité du registre fonctionnel. Un ancien coffre dépourvu de marqueur indique
`unavailable`. Les plafonds de lignes ou d’octets sont distingués lorsque
leurs marqueurs ont pu être conservés. Une population produit inconnue
n’est pas représentée par zéro.

Le diagnostic avancé après validation représente l’aperçu Rust effectivement
contrôlé ; ni une simple préparation ni la seule réouverture ne prouvent un
export. L’export et la restauration restent vérifiés séparément. La présence
d’une preuve dans le coffre ne dispense d’aucun contrôle de source, de
confidentialité ou de restauration.
