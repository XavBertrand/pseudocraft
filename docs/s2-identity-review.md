# S2 · Rapprochements d’identité proposés

Référence de comparaison : develop `1aeb67545bd7e5f0f34f7b537db7d541a3f1343b`. La détection S2 n°2, S0 LegalFr, le moteur M8, les règles indépendantes et le garde conservent leurs politiques. Aucun label, poids ou seuil n'est modifié. Pas de Qwen dans le portable S2.

## De la preuve au geste de revue

1. **Proposer.** La préparation ne travaille que sur des plages S2 déjà admises en revue. Les observations natives publiées et les composants nominatifs compatibles étayent la forme, jamais la sensibilité ou la propriété à eux seuls. Le parseur M8, les civilités, les particules, les initiales et les formes de rendu existantes sont réutilisés.
2. **Proposer en groupe.** Une répétition exacte d'un nom complet peut partager une ancre, y compris à plusieurs pages. Une civilité concordante ou une déclaration explicite peuvent renforcer un lien partiel. Une contradiction de civilité, une distinction explicite, un homonyme déjà connu ou un propriétaire historique incompatible empêchent le groupement. L'ordre des mentions et la distance ne sont pas des conditions de rapprochement nominatif ; les déclarations explicites restent, elles, locales et dirigées.
3. **Proposer à l'unité.** Une graphie plausible (prénom ou patronyme seul, initiales, variante d'accent, de prénom intermédiaire ou forme inversée) peut présenter des propriétaires possibles avec leurs contextes. Ces choix ne sont jamais cochés dans un groupe. Les suggestions ne sont pas transitives et ne traversent pas les documents.
4. **Confirmer.** Un clic explicite peut confirmer une ancre et ses membres sélectionnés, ou uniquement un lien individuel. Rust valide chaque plage, la forme, l'ancre, la révision et la confirmation de cette ancre. Les exceptions restent en revue, les autres décisions ne changent pas, et le garde reste inchangé.

Une même graphie peut encore désigner deux personnes sans indice observable. Les groupes sont des suggestions à vérifier, pas des attributions sûres. Aucun rapprochement ne modifie automatiquement un masque, une décision ou le dictionnaire. Si la preuve suffisante manque, ou si le nombre de mentions dépasse la borne de travail du résolveur, la revue ordinaire reste disponible.

## Qualification

- Rust : cas ciblés de confirmations et de refus, formes dérivées, pseudonymes et restauration.
- React : sélection et exclusion d'occurrences dans un groupe, confirmation explicite, maintien des autres obligations, annulation.
- Windows natif : cache froid avec modèles épinglés, exécution hors ligne sans Qwen, export/restauration, REG-04 sans dérogation puis test dédié sur les 22 documents DEV et les 4 témoins REG synthétiques existants. Les annotations officielles sont vérifiées avant usage ; elles ne sont pas injectées dans l'inférence ou la décision de proposer un lien.
- Le test d'identité compare l'état sans liens confirmés, les propositions et les liens effectivement validés dans un scénario à décisions synthétiques documentées. Il sépare personne, organisation, homonymes et approximation des mentions partielles. Les plages dont la sensibilité n'est pas couverte par l'oracle ne sont pas validées ; les blocages sont comptés. Il compare les plages réellement substituées par le garde et la restauration octet à octet après réouverture. Seuls des totaux sont archivés.
- La première tentative (`710182e`) n'a proposé aucun lien sur 26 documents et 615 paires annotées. La seconde distingue le partitionnement des groupes non filtrés, les options individuelles directes et le sous-ensemble des liens appuyés par les annotations jusque dans l'export. Elle publie également une borne de gestes hors groupes historiques et la durée du seul résolveur sur CPU (temps écoulé, hors inférence).
- Les « actions modélisées » sont un décompte d'un scénario synthétique (dont un test de geste dans l'interface) et non une mesure de temps ou de charge sur des utilisateurs. Une abstention n'est pas une erreur de rattachement ; les cas bloqués ne sont pas des exports valides. Une restauration exacte n'est pas une qualification générale de confidentialité.

Le job déjà établi pour S2 construit un portable CPU-only et ne publie que ses preuves de qualification. Pour reproduire le portable sur Windows x64, utiliser `./scripts/build-portable-windows.ps1 -Backend cpu -S2` dans le checkout du SHA de la PR, sur un lecteur Windows local.
