# S2 · Rapprochements d’identité proposés

Référence de comparaison : develop `1aeb67545bd7e5f0f34f7b537db7d541a3f1343b`. La détection S2 n°2, S0 LegalFr, le moteur M8, les règles indépendantes et le garde conservent leurs politiques. Aucun label, poids ou seuil n'est modifié. Pas de Qwen dans le portable S2.

## De la preuve au geste de revue

1. **Proposer.** La préparation de revue travaille sur les plages S2 déjà admises et en attente et sur leur preuve native à bornes exactes. Elle ne pose aucun masque, n'invente aucune détection ou identité, n'écrit pas dans le dictionnaire et ne résout aucune obligation. Elle réutilise notamment le parseur des formes historiques, les indices de civilité et le rendu réversible des pseudonymes. Une graphie, une civilité ou un fragment seul ne valide pas un propriétaire. Abandonner une proposition en cas de preuve absente, de concurrents ou d'incompatibilité ; aucune propagation transitive ni entre documents.
2. **Confirmer.** Une seule confirmation explicite peut valider l'ancre et un ensemble choisi de mentions déjà en revue. Les contextes restent visibles ; décocher une mention la laisse en attente. Rust contrôle chaque plage, l'ancre et la révision, puis utilise le propriétaire explicite et sa forme. Les autres choix, notamment les obligations critiques, restent intacts. Le garde et la transaction d'export sont inchangés.

Le mécanisme privilégie les preuves fortes et peut s'abstenir. Il n'est ni un moteur de coréférence global ni une autorisation de rattacher automatiquement des homonymes, des prénoms partagés ou des graphies issues d'OCR.

## Qualification

- Rust : cas ciblés de confirmations et de refus, formes dérivées, pseudonymes et restauration.
- React : sélection et exclusion d'occurrences dans un groupe, confirmation explicite, maintien des autres obligations, annulation.
- Windows natif : cache froid avec modèles épinglés, exécution hors ligne sans Qwen, export/restauration, REG-04 sans dérogation puis test dédié sur les 22 documents DEV et les 4 témoins REG synthétiques existants. Les annotations officielles sont vérifiées avant usage ; elles ne sont pas injectées dans l'inférence ou la décision de proposer un lien.
- Le test d'identité compare l'état sans liens confirmés, les propositions et les liens effectivement validés dans un scénario à décisions synthétiques documentées. Il sépare personne, organisation, homonymes et approximation des mentions partielles. Les plages dont la sensibilité n'est pas couverte par l'oracle ne sont pas validées ; les blocages sont comptés. Il compare les plages réellement substituées par le garde et la restauration octet à octet après réouverture. Seuls des totaux sont archivés.
- Les « actions modélisées » sont un décompte d'un scénario synthétique (dont un test de geste dans l'interface) et non une mesure de temps ou de charge sur des utilisateurs. Une abstention n'est pas une erreur de rattachement ; les cas bloqués ne sont pas des exports valides. Une restauration exacte n'est pas une qualification générale de confidentialité.

Le job déjà établi pour S2 construit un portable CPU-only et ne publie que ses preuves de qualification. Pour reproduire le portable sur Windows x64, utiliser `./scripts/build-portable-windows.ps1 -Backend cpu -S2` dans le checkout du SHA de la PR, sur un lecteur Windows local.
