# Revue groupée — protocole Windows U0/U1/U2

Statut : protocole de recherche avant mesures. Branche indépendante de la PR57. B2 et C11 exclus ; aucun modèle, aucune inférence, aucune donnée privée, aucun accès VAL/TEST. La correction Windows déjà qualifiée reste isolée.

## Configuration et données

- U0 : l'interface actuelle, avec son parcours de revue ordinaire.
- U1 : même interface et mêmes protections, plus confirmations A (graphies intégrales identiques).
- U2 : U1 plus suggestions A5 soumises à confirmation. L'étiquette « établie » est réservée aux attributions déjà établies par Rust ; aucune fusion automatique nouvelle.
- UI-1 : témoin court existant et témoins explicites de contradiction / attribution insuffisante. Audit de l'action atomique, de l'annulation, de l'état périmé, de l'export et de la restauration.
- UI-2 : texte autonome synthétique, observations injectées et vérité terrain hors application. Identités, canon et offsets stables ; profils WebView2 et états initiaux frais, mêmes dimensions et échelle d'affichage.
- N'exécuter aucune préparation avec le corrigé accessible au processus ni aucune décision par appel IPC direct pour compter un geste. Les validations Rust et les refus périmés peuvent être testés séparément par injection et ne sont alors pas crédités comme des gestes.

## Parcours comparables

Préparer les plans à partir des mêmes octets. Vérifier la parité des protections de départ et enregistrer séparément la construction des suggestions. Les clics, touches et défilements proviennent du parcours visible ; aucune ouverture, désélection, décision ou navigation implicite du pilote. Le script peut utiliser le corrigé pour jouer l'objectif prédéfini d'un lecteur attentif, pas pour masquer les cas litigieux ni accepter un groupe impureté inconnue gratuitement. Inclure une inspection, un retrait et une correction explicites sur les cas prévus. Comparer les partitions finales, et non le texte des pseudonymes choisi par la fixture.

Distinguer (a) le parcours principal apparié, (b) le scénario d'erreur/correction et (c) les tests négatifs d'autorité. Ne pas additionner des opérations propres à un seul profil dans un total commun. Laisser en revue les occurrences non attribuables ; vérifier que leur protection obligatoire reste active et que l'export est bloqué si une obligation reste sans décision. Sur le scénario exportable, vérifier les octets effectivement exportés, l'absence de fuite nouvelle et la restauration octet pour octet après redémarrage du vrai processus, en conservant la persistance native. Écarter toute comparaison où la qualité finale ou le nombre d'entrées à traiter diffère.

## Comptage

Le total physique = somme des clics, activations clavier et gestes de défilement envoyés au produit (hors préparation, assertions, remise à zéro et redémarrage technique). Une action de clavier avec modificateur compte pour une activation ; les frappes de texte sont rapportées à part et incluses selon le mode de saisie documenté. Un clic qui ouvre et sélectionne reste un seul geste : les ouvertures, dépliages individuels, sélections, désélections, navigations, confirmations, corrections et annulations sont des sous-comptes sémantiques non additifs. Relever les décisions Rust encore en attente, sans les confondre avec les gestes.

Le volume de lecture est un proxy : compter les extraits effectivement visibles (géométrie de rendu, zone de défilement et viewport, non réduits à une présence DOM), leurs mots distincts par extrait et le volume cumulé par impression. Tracer les visites et reprises de contexte. Les mots visibles ne sont ni nécessairement lus ni compris ; ne pas convertir cette mesure en temps humain. Mesurer séparément le temps Rust (ex. préparation, propositions, validation) et la latence UI jusqu'à une carte interactive et visible. Rapporter le temps WebDriver seulement en tant que durée du test.

## Interprétation et publication

Sur UI-2 seulement, réduction = 1 - gestes U1 ou U2 / gestes U0, à qualité équivalente. Une baisse ≥ 50 % est une cible de recherche, pas une permission de changer un garde. En cas de taux différent selon les étapes, publier le détail, pas uniquement le meilleur agrégat. Ne jamais présenter une estimation arithmétique, un test composant, ni un rendu Chromium Linux comme une mesure Windows. Une cellule non exécutée ou incomparable reste non mesurée. Captures/vidéo exclusivement synthétiques ; aucun contenu original ou données d'annotations privées dans les artefacts.
