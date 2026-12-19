# Proposition à valider : non-régression d’intégration et qualification produit

**Aucun changement actif.** Ce document ne change ni le merge de PR57, ni les workflows, ni la configuration GitHub. Les essais, données, garde-fous et seuils existants restent intacts.

## Constat vérifié

- Les bras `s2-develop` du comparateur V1/V2 sont fixés à `1aeb67545bd7e5f0f34f7b537db7d541a3f1343b`. Voir les matrices YAML, `run-native-ci.ps1` et `validate_execution.py::arms`. Ce bras n’est pas la base immédiate de la PR57 (`develop=ff0e9c078e79e58de6bb948bbc65be653e265c32` lors de la lecture). Ne pas recycler ses chiffres pour justifier une non-régression face à la base actuelle.
- L’ancien head PR57 `0ffd0511464133e0e5d624ef0c43ecaac0d62c23` a un résultat V1 [infrastructure interrompue](https://github.com/XavBertrand/pseudocraft/actions/runs/50234473298), et un résultat V2 [infrastructure valide, produit rouge](https://github.com/XavBertrand/pseudocraft/actions/runs/50234473263). Le [contrôle de non-régression de confidentialité](https://github.com/XavBertrand/pseudocraft/actions/runs/50234473394/job/154941544336) du workflow M7 externe est vert séparément. V1 produit absolu n’a pas de résultat exploitable sur ce head. V2 a son propre échec absolu, distinct du garde de confidentialité.
- Les agrégateurs d’intégration V1/V2 existants exigent le verdict produit hors exceptions limitées bootstrap et périmètre strict Core V2. PR57 n’entre pas dans ces exceptions. Le passage d’un résultat absolu au rouge n’atteste pas une régression relative, et l’observation historique ne suffit pas à autoriser un merge.
- Lecture API : `develop` est protégé ; la vue de branche retourne `required_status_checks.contexts=[]` et `checks=[]` ; la liste des rulesets du dépôt retourne `[]`. Le détail de la protection requiert une permission d’administration absente. Ne pas déduire qu’il n’existe aucun contrôle structurel ou d’approbation ; le propriétaire doit vérifier le détail avant toute configuration.

## Architecture de changement proposée

**Voie absolue inchangée.** Exécuter les mêmes workflows V1/V2 et les mêmes `compare.py`, oracles, corpus, seuils et budgets. Le résultat produit reste un vrai échec Actions, visible en rouge, sans `continue-on-error`, sans substitution de baselines. L’interface de rapport distingue « témoin historique » et « base de PR » dans une synthèse séparée, sans modifier les artefacts historiques. Un résultat absolu positif reste nécessaire pour la qualification produit/publication quand elle est requise.

**Voie relative nouvelle.** Ajouter (après accord) ces fichiers :

| Fichier proposé | Contrat |
|---|---|
| `.github/workflows/legal-acceptance-non-regression.yml` | Déclenchement sur PR vers `develop`, un agrégateur au nom stable, à permissions lecture. Extraire les SHA complets de l’événement. Qualifier la base et la tête exactes sans réutiliser un résultat non apparié. Révoquer toute preuve si la base ou la tête change avant décision. Aucun contournement par chemins pour PR ordinaires. |
| `benchmarks/legal-acceptance-non-regression/run-paired-native.ps1` | Orchestrer deux exécutions du mode candidat des lanceurs figés V1/V2 dans des dossiers séparés, validant le SHA détecté dans le checkout. Une fois par SHA, version et voie, mêmes versions du corpus, outil, profil CPU S2 sans Qwen, session neuve. Exécuter aussi le parcours WebView2 réel et REG-04 des deux bras avec le même évaluateur. Pas de relecture d’un document privé. |
| `benchmarks/legal-acceptance-non-regression/validate_pair.py` | Vérifier inventaire et absence de doublons, SHA base/head/binaire, manifestes, version/profil, outillage figé, preuve native/UI au bon stade ; toute absence de preuve requise ou incohérence d’infrastructure est rouge. |
| `benchmarks/legal-acceptance-non-regression/score_pair.py` | Comparaison par scénario et par assertion de référence, non par moyenne, sans seuil absolu nouveau. Mesurer les pertes séparément des gains et les détails de non-observabilité. Ne produire que des agrégats sans contenu. |
| `benchmarks/legal-acceptance-non-regression/test_contract.py` | Cas contrastés ci-dessous, budget d’exécution dédié, puis runs de démonstration indépendants sur paire propre et régression synthétique volontaire. Aucun usage de données privées ou VAL/TEST. |

### Paires, statuts et décision

1. **Complétude d’abord.** Qualifier 6 scénarios par version sur les deux bras, avec traces natif/UI et garde REG-04 selon périmètre. Aucun fichier manquant, ancien SHA, manifeste croisé, perte de stage de comparaison ou infrastructure incomplète ne peut devenir vert par zéros ou saut de job. Les deux bras emploient le même évaluateur explicitement figé et vérifié, jamais deux méthodes opportunistes ; l’évaluation de la gouvernance elle-même doit valider son nouvel évaluateur avant activation.
2. **Confidentialité et fidélité non compensables.** Nouvelle fuite/mention critique non protégée, nouvel invariant touché, perte de protection ou restauration non exacte, nouvelle fausse fusion : échec sur un seul scénario/identifiant de référence. Calculer les ensembles d’assertions source par scénario (en mémoire, géométrie et type alignés), pas les marges seules : un gain ailleurs ne compense pas une perte. Aucun contenu, alias ou texte dans les rapports exportés. Maintenir les contrôles IBAN, Gretel et M7 existants.
3. **Régression fonctionnelle.** Un document précédemment exportable et restaurable qui ne l’est plus, une nouvelle raison de blocage ou un stade atteint moins avancé : rouge. Un blocage sûr déjà présent n’est pas une fuite : si les deux exécutions démontrent le même garde au même stade, les tests réellement opérés se comparent et les stades aval sont marqués **non observables**. Aucun « export sûr démontré » en l’absence d’export. Une situation ambiguë, une raison différente ou une preuve incomplète restent indéterminées et ne valident pas la paire. Préciser en configuration quelles mesures aval deviennent inapplicables sur un blocage identique ; pas de dérogation implicite pour une classe de PR.
4. **Précision, rappel et revue.** Comparés à périmètre et stade identiques, par document, sans écraser un changement de dénominateur ni confondre plages Rust, actions groupables et gestes observés. Rapporter également les budgets absolus existants dans la voie absolue. La gouvernance initiale ne devrait pas autoriser une dégradation compensée par un autre document sans politique ultérieure explicite. Un statut produit rouge n’est jamais converti en vert parce que la paire reste stable.
5. **Rapport et sécurité CI.** Afficher séparément le statut de chaque voie, base/head/manifestes et stades prouvés. Ne faire aucune publication des données, ne pas relancer un modèle hors protocole et ne pas exploiter les partitions réservées. Ne pas utiliser `pull_request_target` pour exécuter des modifications non fiables avec permissions élevées. Un check requis doit être réellement exécuté par GitHub Actions et ne pas être satisfaisable par un nom équivalent sur une autre source.

| Contraste d’acceptation de la nouvelle voie relative | Résultat requis |
|---|---|
| Deux bras équivalents, tous deux sous le seuil absolu, preuves appariées complètes | relatif vert ; absolu reste rouge et visible |
| Compte critique égal mais la cible B nouvellement fuit pendant que A est corrigée | relatif rouge |
| Même total d’exports mais permutés entre deux dossiers | relatif rouge |
| Base et tête démontrent le même refus sûr, aucun export | relatif comparé seulement sur périmètre atteignable ; aval non observable, mention explicite |
| Refus nouveau, ou « product_blocked » cachant une erreur pilote non typée | relatif rouge |
| Preuve REG-04/Rust/UI manquante, artefact historique ou base changée | relatif rouge ; nouvelle paire nécessaire |
| Référence absolue, ordre d’oracle, budget ou seuil modifiés | rejet du changement de gouvernance ; réexaminer séparément |

## Ordre d’activation, à valider

1. Faire relire cette proposition et vérifier les paramètres de protection détaillés par une personne autorisée. Séparer cette évolution dans sa propre PR.
2. Ajouter la voie relative en observation sans changer les protections ni le statut exigé. Démontrer les témoins contrastés et qu’un artefact ancien ne peut pas valider une paire.
3. Soumettre une décision distincte sur les contrôles obligatoires. Après autorisation, faire du statut relatif stable un contrôle obligatoire, en maintenant toutes les protections existantes de sécurité ; les statuts absolus restent rouges lorsque mérités, visibles et requis par la politique de qualification produit. Placer éventuellement les anciens agrégateurs absolus hors blocage de fusion *uniquement* grâce à cette décision explicite et auditée, jamais en rendant leurs jobs verts artificiellement.
4. PR57 conserve ses seuils, ses gardes et sa condition actuelle de fusion. Une éventuelle nouvelle politique ne peut lui être appliquée rétroactivement que sur ordre explicite et après mesure appariée fraîche.
