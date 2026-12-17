# M7.3 · Résolveur à preuves par occurrence

**Statut : proposition validable, moteur inchangé.** La PR #35 clôt
l’investigation. Le mode d’observation et tout changement d’attribution
seront développés dans une PR distincte, depuis `develop`. L’extraction
PDF/OCR, GLiNER, ses seuils, l’arbitrage des limites, les gardes de
confidentialité, le dictionnaire et l’export ne changent pas ici.

L’[essai initial](M7-3-IDENTITY-ORACLE.md) fournit le contre-exemple :
deux homonymes à quatre occurrences donnent quatre paires interpersonnes
fusionnées, que les limites viennent de GLiNER ou de l’oracle. Deux
conflits de patronyme partagé avec civilités distinctes survivent à
l’oracle. Cela justifie de traiter d’abord l’identité, pas d’abaisser
un seuil de détection. Cela ne démontre ni la fréquence de ces défauts
en production ni l’efficacité de la solution proposée.

## Choix : graphe biparti borné, sans fusion par graphie

Une **mention** est une occurrence typée dans une révision du texte.
Une **identité candidate** est une hypothèse ancrée par des mentions
ou une identité persistante déjà vérifiée. Le lien dirigé d’une
mention vers une hypothèse porte les observations **pour cette
occurrence**. Une graphie normalisée indexe des hypothèses : plusieurs
peuvent partager la même clé, y compris le nom complet. La clé n’est
jamais un identifiant. Une attribution faible d'une mention ne crée
pas d’ancre et ne sert pas à attribuer d’autres mentions.

### Contrat Rust proposé

Types internes, non sérialisés par défaut. Les identifiants sont locaux à
l’analyse, pas des pseudonymes ni des clés persistées. Les intervalles
réutilisent `ByteSpan` demi-ouvert UTF-8 ; le texte et la protection des
plages restent ceux de la révision productrice.

```rust
struct Mention {
    id: MentionId,
    span: ByteSpan,
    category: Category,
    origin: MentionOrigin,
}
struct OwnerHypothesis {
    id: OwnerId,
    category: Category,
    anchors: Vec<MentionId>,
    prior_owner: Option<CheckedOwnerRef>,
    // Une graphie normalisée peut indexer plusieurs OwnerId.
}
struct Evidence {
    kind: EvidenceKind,             // énumération fermée et versionnée
    polarity: Polarity,             // RetrievalOnly, Support, Counter, Excludes
    family: EvidenceFamily,         // identité, rôle, structure, décision vérifiée…
    witness: WitnessId,             // ancre ou déclaration indépendante
    scope: TextScope,               // occurrence, paragraphe, section, révision
    provenance: EvidenceOrigin,     // règle, structure fiable, décision validée…
}
struct CandidateAssessment {
    mention: MentionId,
    owner: OwnerId,
    fit: TechnicalFit,              // Eligible, Incompatible(code), Unknown
    evidence: Vec<Evidence>,
    plausibility: Plausibility,      // Excluded, Weak, Corroborated, Contested
    coverage: AssessmentCoverage,   // Complete, Incomplete(code), OutOfScope
    authorization: AutoPolicy,      // NotAuthorized(code), EligibleUnderPolicy
}
enum ProposedAttribution {
    Attach(OwnerId),
    KeepDistinct(OwnerId),           // ancre indépendante, pas un pari sur un alias
    Review(ReviewReason),
    NotObserved(IncompleteReason),
}
```

Le traitement en observation sépare encore `EligibleUnderPolicy` de
toute autorisation réelle : il ne peut jamais publier ni changer une
décision. Plus tard, une proposition admissible devra repasser par
les validations d’affectation actuelles. La compatibilité technique
ne dit que « applicable sans violer les contraintes de catégorie,
de révision et de substitution ». Elle ne prouve aucune identité.
Un veto de contexte ou une incompatibilité est conservé jusqu’au plan,
avec son motif ; le dictionnaire de graphies ne peut pas le réintroduire
comme preuve positive ni le masquer parmi des choix recommandés.

### Preuves, contre-indices et portée

| Famille | Exemple | Effet autorisé |
| --- | --- | --- |
| Recherche lexicale | même prénom, même nom complet, variation de ponctuation | recherche uniquement |
| Relation explicite | rôle relié sans équivoque à une ancre nommée dans le même passage | soutien local, avec provenance |
| Continuité structurelle | même fil de rôle dans une section établie, sans changement de référent | soutien de portée limitée, pas une clé d’identité |
| Contre-indice | changement de partie ou de section, titre discordant, référents concurrents | conteste ; ne vaut pas toujours exclusion dure |
| Exclusion dure | distinction explicite de deux personnes, décision vérifiée de séparation, incompatibilité de catégorie | interdit la fusion ; aucune compensation par un score |

Plusieurs indices tirés du même mot, de la même fenêtre ou du même
ancrage dérivé ne valent pas plusieurs témoins indépendants. Dédupliquer
par (famille, témoin, portée, polarité). Rôle ou civilité seuls ne
sont généralement ni preuve suffisante ni veto absolu. La provenance
incertaine, par exemple une séparation de sections déduite d’un OCR
ambigu, ne permet pas une attribution automatique. Un propriétaire
historique stabilise une identité déjà confirmée ; il ne rend pas
une nouvelle occurrence automatiquement plausible par sa graphie.

## Algorithme déterministe

1. **Construire les ancres et indexer.** Dans l’ordre du texte, créer
   les hypothèses à partir de mentions complètes et de l’historique
   vérifié. Des contextes qui distinguent deux personnes gardent deux
   ancres, même pour une graphie identique. Pour chaque occurrence,
   générer une liste bornée par graphie et contexte, avec une clé de
   tri stable. Les trous de détection conservent les garde-fous actuels.
2. **Évaluer localement.** Conserver séparément les candidats trouvés,
   ceux qui passent la compatibilité technique, ceux corroborés et les
   motifs de rejet. Une occurrence ne propose un lien automatique que
   si l’ancre est admissible, les témoins prévus par la politique sont
   présents, le périmètre est complet, aucun veto ne s’applique et un
   seul propriétaire non contesté l’emporte selon la politique.
   Un ex æquo reste ambigu ; l’ordre stable rend les traces reproductibles,
   pas le rattachement arbitraire.
3. **Vérifier la transitivité avant de publier une proposition.** Ne
   mettre dans les composantes positives que les liaisons déjà prouvées
   indépendamment. Les graphies identiques, liens faibles et candidats
   en revue ne sont jamais des ponts. Les ancres peuvent être rapprochées
   uniquement par une preuve entre ancres, pas parce qu’elles partagent
   une mention hésitante. Construire les composantes tentatives, puis
   vérifier **toutes** les exclusions connues contre cette fermeture.
   Si A–B et B–C sont positifs, mais qu’A–C est exclu, ne pas choisir
   un ordre de fusion favorable : ne valider aucune fusion litigieuse
   de cette composante. Préserver les liens internes déjà validés qui
   ne dépendent pas du pont et le démontrer par la portée des preuves ;
   sinon mettre le périmètre en revue. Une ambiguïté dans une occurrence
   n’annule pas les liens d’une section indépendante.
4. **Matérialiser le plan.** Fournir au plan actuel la proposition,
   les motifs typés et les éléments ambigus. Ne pas partager le même
   pseudonyme entre identités distinctes. Une abstention d’attribution
   ne déclasse jamais le caractère sensible : garder les contrôles
   actuels de revue ou de masquage autorisé, et ne jamais compter un
   masque neutre comme un rattachement réussi. Aucune réécriture,
   validation de révision, restauration ni publication nouvelle dans
   le mode ombre.

**Pont vers le dictionnaire existant.** Un `OwnerId` d’analyse n’est
pas un identifiant persistant. Le cœur peut aujourd’hui reconnaître
un propriétaire par sa forme canonique ; écrire les deux hypothèses
homonymes avec cette même clé annulerait le bénéfice du graphe.
L’adaptateur devra réutiliser un propriétaire historique confirmé ou un
mécanisme de séparation déjà validé, et interdire toute attribution
automatique qu’il ne sait pas représenter sans collision. Tester le
cas d’un même nom attribué à deux personnes avec des substitutions et
une restauration exactes, puis la réouverture de la révision. Si une
évolution de schéma/persistance devient nécessaire, l’isoler et la
qualifier avant d’activer l’attribution. Ne jamais modifier les
dictionnaires historiques pour réparer un lien courant.

### Coût et garde-fous

Pour L octets, M mentions, A ancres, E liens effectivement retenus
dans le graphe (preuves compactes et dédupliquées) et X incompatibilités
explicites, et T candidats/indices examinés avant rejet, viser
O(L + (M+A+T+E+X) log(M+A+T+E+X)) au pire pour les index,
les fenêtres bornées et les tris. Balayer les candidats en flux pour
ne pas stocker tous les refus dans le mode normal. Le parcours des composantes et
l’application des exclusions connues coûtent ensuite
O((M+A+E+X) α(M+A)), mémoire O(M+A+E+X) hors texte.
Les exclusions de catégorie se testent sans matérialiser le produit
cartésien. Il n’y a pas de fermeture positive par graphie ni de recherche
globale de clique. La construction doit compter **le travail tenté**
avant de retenir des liens, sinon un patronyme fréquent peut coûter
quadratique même si la structure finale est petite. Limiter la taille de
chaque liste et le travail total ; mesurer CPU et pic mémoire, pas un
seuil arbitraire de nombre de noms. Si un plafond cache une partie des
candidats, aucune attribution fondée sur l’absence de concurrent
n’est autorisée. Marquer l’analyse incomplète à la portée la plus
petite démontrable ou au document entier ; tracer le dépassement sans
écrire du texte sensible. Vérifier déterminisme sous permutation,
déduplication des preuves et frontières des budgets.

## Intégration par étapes (future PR distincte)

1. **Observation seule.** Dans `propagate`, émettre les candidats
   et leur applicabilité après filtrage contextuel, les invalidations
   de forme courte, puis les revendications transmises. Relier au
   plan produit par `prepare_review` via l’intervalle et la catégorie.
   Comparer « entré par graphie », « corroboré localement », « proposé
   en revue » et « affecté ». Les motifs déjà perdus dans les traces
   sont `OutOfScope`, notamment la récupération de noms et les chemins
   non instrumentés. Ne pas reconstruire de fausses preuves à partir
   du booléen `compatible`.
2. **Propositions en mode ombre.** Calculer les liens et les incompatibilités
   sans modifier `DetectionReport`, le plan effectif, ses décisions ni
   le document exporté. Évaluer d’abord oracle, puis détection normale.
   Vérifier par égalité des sorties que le mode ombre ne modifie
   aucune décision existante, y compris après réouverture et historique.
3. **Activation séparément autorisée.** D’abord empêcher les fusions
   prouvées incorrectes et garder les rattachements corroborés.
   Ensuite seulement consolider davantage d’alias et réduire les
   décisions. Sur les témoins critiques d’acceptation, une fusion
   incorrecte restante interdit d’autoriser le rattachement automatique
   du périmètre concerné. Chaque activation exige les contrôles actuels de
   confidentialité, intégrité, restauration exacte et DPAPI Windows.
   Aucun changement de modèle, d’OCR, de révision historique ou d’export
   n’est nécessaire pour instruire les deux premières étapes.

## Qualification sans biais de couverture

- Conserver sans modification les **8 cas de régression** et leur
  [mesure quantitative](M7-3-IDENTITY-ORACLE.md). Figer séparément
  un lot écrit avant tout changement du moteur et sans voir ses
  prédictions. Ne pas utiliser ses cas individuels pour ajuster règles,
  scores ou paramètres. Publier les empreintes, version, tailles et
  résultats agrégés ; conserver les exemples indépendants hors de la
  branche de développement. Un jeu de régression n’est plus un holdout
  dès qu’il a servi à ajuster une règle.
- Geler une référence par occurrence (intervalle UTF-8, catégorie,
  propriétaire ou indéterminable) et conserver des paires explicitement
  incompatibles. Tester homonymes exacts, prénoms et patronymes partagés,
  variantes, civilités, mentions éloignées, changement de portée, fonctions
  similaires et ponts transitifs. Les inconnues ne deviennent pas des
  propriétaires distincts par défaut.
- Exécuter référence/candidat avec mêmes TXT, annotations, modèles,
  seuils et budgets. D’abord l’oracle à intervalles parfaits, puis
  l’automatique avec le vrai GLiNER. Le contexte d’un dossier enregistré
  et la restauration Windows se qualifient à part. Aucun oracle n’est
  un test de fuite complète du document ni un remplacement du corpus
  strict.
- Sur **toutes** les paires annotées, publier placements corrects,
  fausses fusions, séparations et paires non résolues. Le dernier total
  ventile détection manquée, frontière/catégorie erronée, revue et
  diagnostic incomplet. Les ratios sur paires comparables restent
  secondaires ; publier la couverture sur dénominateurs fixes et les
  transitions de chaque paire (correct→erroné, correct→abstention, etc.).
  Sur toutes les occurrences : rattachements établis, abstentions,
  revue obligatoire, comparabilité et budgets. Une retombée en revue
  peut être plus prudente, mais n’est pas une attribution correcte.
- Priorité bloquante : aucune nouvelle fusion critique, aucune perte
  silencieuse, aucune nouvelle fuite critique, restauration à 100 % et
  aucun affaiblissement des garde-fous. Signaler toute perte de
  rattachement déjà correct, même si les faux rapprochements baissent.
  Comparer aussi les témoins extrêmes « tout séparer » et « tout
  mettre en revue » pour s’assurer qu’ils ne gagnent pas la qualification.
  Les seuils de rappel et de charge de revue ne se fixent qu’après la
  baseline, en fonction de l’incertitude et par famille, jamais en
  réduisant artificiellement les paires comparables.

### Rejouer le lot indépendant figé

Le lot v1 comprend **16 mini-documents entièrement synthétiques, 63 mentions,
8 indéterminables et 35 paires négatives critiques**. Il a été écrit
indépendamment du plan d’implémentation, avant tout changement moteur et
sans regarder les prédictions. Les 8 anciens cas restent le lot public de
régression. Les textes et les annotations v1 sont livrés séparément au
responsable de qualification, hors Git et hors CI. Les deux empreintes et
les dénominateurs sont dans le [manifeste](../../benchmarks/m7/identity-diagnostic/identity_holdout.lock.json).

Depuis la racine du dépôt, après avoir extrait le lot dans un dossier
privé hors Git et préparé les actifs épinglés :

```bash
OUT="$(mktemp -d "$HOME/pc-m73-qualification.XXXXXXXX")"
python3 benchmarks/m7/identity-diagnostic/qualify_holdout.py \
  --fixture-dir "$HOLDOUT" --binary ./target/release/m73-identity-diagnostic \
  --models "$MODELS" --ort "$ORT" --out "$OUT"
```

Sous Windows natif, utiliser Python 3.11, le binaire `.exe`, la DLL ONNX
locale et un dossier privé vide sous `LOCALAPPDATA`. Vérifier les
empreintes avant de lancer les deux versions. Le script refuse un lot
retouché et des paires critiques qui n’opposent pas deux propriétaires
annotés distincts. Les traces par cas restent locales ; seul le fichier
`independent-qualification-aggregate.json` est partageable. Pour une
qualification avant/après, conserver les traces des deux versions dans
des dossiers distincts pour que la personne en charge de la qualification
puisse vérifier les transitions par paire sans envoyer les annotations
ni les textes aux développeurs. L’agrégat versionné n’est pas à lui seul
un relevé des transitions entre deux futures versions : il compare ici
l’automatique et l’oracle du **même** moteur de référence.

### Baseline indépendante v1, avant toute modification du résolveur

Mesure Linux x86-64 CPU avec le vrai GLiNER ONNX et ORT épinglés, sur
l’arbre moteur inchangé de `39801f06f9bab808c42d4e8f82d910a828cba2fc`.
Les deux modes utilisent exactement le même texte et les groupes annotés
ne sont jamais transmis au résolveur. Seuls les
[totaux du lot](../../benchmarks/m7/identity-diagnostic/identity_holdout.baseline.json)
sont versionnés. Les résultats par famille et les fichiers par cas
restent chez la personne en charge de la qualification.

| Dénominateur fixe | Automatique | Oracle |
| --- | ---: | ---: |
| Mentions exactes (sur 63) | 52 | 63 |
| Mentions de propriétaire connu dans un groupe proposé (sur 55) | 44 | 48 |
| Indéterminables dans un groupe proposé (sur 8) | 0 | 4 |
| Décisions obligatoires sur le lot | 8 | 11 |
| Paires même propriétaire : correctes / séparées à tort / non comparables (sur 25) | 6 / 4 / 15 | 5 / 12 / 8 |
| Paires propriétaires distincts : correctes / fusionnées à tort / non comparables (sur 49) | 28 / 6 / 15 | 33 / 6 / 10 |
| Dont paires négatives critiques : correctes / fusionnées à tort / non comparables (sur 35) | 19 / 4 / 12 | 24 / 4 / 7 |

Les mêmes quatre fusions critiques persistent malgré les mentions
exactes. Huit séparations supplémentaires deviennent visibles parce que
les paires deviennent comparables ; une paire autrefois correctement
regroupée passe en revue. Les quatre indéterminables dans un groupe
proposé en mode oracle ne sont pas quatre succès ni nécessairement
quatre fusions : leur propriétaire n’est pas déterminable. Cette
baseline n’est pas une estimation de la fréquence des problèmes en
production, ni une validation d’un export réel.
