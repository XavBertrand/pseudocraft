# C11 : consolidation documentaire des mentions nominales

Branche de recherche, sans changement des poids, des seuils ou des requêtes
S2, ni du contrat d’export et de restauration. Le correctif d’interface
des exports de diagnostic reste inclus. Aucun corpus réservé, texte de
dossier réel ou résultat par graphie réelle n’entre dans cette qualification.

## Diagnostic causal avant modification

| Étape | Ce qui est démontré dans le code de départ | Ce qui ne se déduit pas d’un total agrégé |
| --- | --- | --- |
| C11 et projection S2 (`nemo_c11.rs`, `experimental_s2.rs`) | Les candidats de fenêtres peuvent partager des bornes et des labels concurrents. Une projection finale non chevauchante ne représente pas tous ces éléments ; le registre de diagnostic avait une limite indépendante. | Une hypothèse sans projection exacte peut être absorbée, déplacée, écartée, ou utile à la revue. L’absence de projection ne démontre ni une perte de couverture ni une occasion d’automatisation. |
| Adaptation (`nemo_adapter.rs`) | Les labels finaux déterminent la catégorie et le chemin initial. Sans Qwen, le fallback reste généralement en revue ; une civilité incorporée peut changer la géométrie revue sans changer le contenu à protéger. | Le label du modèle, même avec un score élevé, ne prouve ni le rôle nominal ni le titulaire. |
| Identité (`nemo_identity.rs`, `identity.rs`) | Les composantes tirées des noms documentaires et celles issues des labels courts étaient mélangées dans le veto de rôle opposé. Une mauvaise étiquette locale pouvait gêner un ensemble entier ; un `person_name` mono-mot sans civilité ne suivait pas le trajet des prénoms. L’absence d’ancre établie, les homonymes et la concurrence des titulaires restent des contraintes différentes. | Le nombre de lignes dû à chacun de ces motifs sur le dossier réel n’est pas calculable sans le rejouer localement avec les nouveaux compteurs. |
| Propositions (`nemo_exact_group_research.rs`, `pseudonyms/review_assignments.rs`) | La création de groupes, la production de candidats individuels et la validation native d’un rattachement sont distinctes : un groupe proposé peut contenir des membres protégés, sans géométrie native exploitable ou soumis à veto. Les options de la revue sont élaborées à partir de la preuve et du dictionnaire autorisés, pas de tout rapprochement lexical. | Le différentiel entre membres Rust et couverture UI n’identifie pas un motif unique ; les appartenances peuvent se répéter. |
| Interface | La géométrie, l’état en attente, la catégorie et l’autorisation d’utiliser la plage interviennent après les vetos Rust. Compter une proposition brute comme une décision économisée est incorrect. | Ni les chemins de décision proposés ni les clics d’un utilisateur ne se déduisent de ces totaux. |
| Réouverture (`review_snapshot.rs`) | Les instantanés historiques restauraient l’observation native après projection mais initialisaient vides les observations produit et les preuves de famille ; le registre C11 diagnostique était en mémoire seulement. | Cela donne un mécanisme reproductible par réhydratation, pas la preuve que les deux exports du dossier réel proviennent du même état applicatif. |
| Garde d’export (`export_guard.rs`) | La couverture obligatoire, les conflits mixtes et la capacité de restaurer les octets sont vérifiés après les propositions. La réduction des lignes de revue n’autorise pas à les contourner. | Une baisse de lignes n’est pas à elle seule une amélioration de confidentialité ou de cohérence. |

## Principe de qualification

Séparer les hypothèses du modèle, l’usage documentaire et la décision sur
chaque occurrence. L’égalité d’une graphie et la répétition ne prouvent
jamais, seules, un titulaire. Une civilité est un indice local ; une
contradiction explicite, un homonyme ou une protection concurrente ne sont
pas neutralisés par un vote, quelle que soit la fréquence des mentions.
Les rapprochements non concluants restent des propositions révisables ou
des abstentions, et la protection est maintenue.

Pour la préservation sémantique, seuls des champs documentaires exacts,
bornés et positivement identifiés sont automatiquement laissés en clair :
par exemple le type de transmission dans son propre champ, ou une date
calendaire entièrement contenue dans le champ « Date du jugement ».
Les dates de naissance, âges, durées, champs mixtes et adresses obfusquées
ne sont pas déclassés par simple manque de ressemblance. Un `middle_name`
sur un rôle générique grammaticalement prouvé ne devient pas un nom. Une
mention intermédiaire isolée sans preuve reste protégée.

L’agrégat sérialise des effectifs, des catégories et des motifs fixes.
Fréquences et nombres de labels sont histogrammés sans publier les
graphies ni leurs empreintes. L’estimation de la charge Rust et la
projection UI doivent être interprétées séparément. La géométrie et
l’identité restent exclusivement dans les traitements locaux autorisés.

## Résultats appariés de l’ablation

Trois récits fictifs et deux points d’injection : le premier conserve les
hypothèses concurrentes et traverse la projection S2 ; le second fournit les
plages finales directement au résolveur. La référence Rust est le SHA exact
`38bda0716543ec9678d01a69714a70a73ffed80f`, recompilé séparément avec seulement
le banc de mesure. Le correctif d’interface qui suit ce SHA ne modifiait
pas les sources Rust.

| Variante | Avant projection : revue / automatiques / candidats / membres éligibles Rust | Injection finale : revue / automatiques / candidats / membres éligibles Rust |
| --- | ---: | ---: |
| R0 : référence | 417 / 27 / 53 / 70 | 457 / 15 / 0 / 82 |
| R1 : transport des hypothèses | 417 / 27 / 53 / 70 | 457 / 15 / 0 / 82 |
| R2+R3 : rôles documentaires + monomots | 364 / 80 / 0 / 70 | 367 / 105 / 0 / 70 |
| R4+R5 : liens explicites + sous-groupes sûrs | 364 / 80 / 7 / 63 | 367 / 105 / 10 / 63 |
| R6 : préservation sémantique bornée | 364 / 80 / 7 / 63 | 367 / 105 / 10 / 63 |

« Candidats » désigne les **lignes** offrant au moins une option et non des
identités nouvelles. Les deux interfaces d’injection ne sont jamais
additionnées pour revendiquer des gains produits. Le recul du nombre de
membres éligibles après R4+R5 est visible : l’option individuelle et le groupe
sûr ne sont pas interchangeables, et une proposition ambiguë n’est pas
créditée. À l’injection native, sur les trois récits, la borne basse Rust
passe de 353 à 306 et l’estimation prudente de 416 à 363. À l’injection
finale : 383 à 309 et 456 à 366. Ce sont des estimations avant vérification
humaine, pas des gestes ni des temps de revue. Les deux variantes les plus
documentées laissent 104 et 105 lignes natives ; la variante sans ancres
suffisantes en laisse 155. Le transport des preuves seul et les filtres
sémantiques stricts n’apportent pas de gain sur ces trois récits.

À **chaque** variante, les deux injections protègent chacune 469/469
mentions après export et restituent exactement les 3/3 originaux. Aucune
fusion automatique incorrecte, violation d’abstention ou atteinte à une
plage à préserver ne survient sur ces témoins. Les ajouts de garde restent
à 29 sur le chemin natif et à 1 en injection finale. Le banc d’export
fournit les décisions de test à partir de la référence fictive, sans
introduire ces références dans les règles du moteur. Il ne prouve donc
pas une protection sans intervention. Les masques de revue, les vetos
et les paires non observables restent consignés dans les résultats détaillés.

Sur un seul processus Linux par variante (six mesures, compilation exclue),
CPU utilisateur + système R0/R6 ≈ 3,26 / 3,74 s, mémoire maximale ≈ 96,1 /
96,4 Mio. Ce sont des mesures exploratoires, pas une mesure répétée de la
latence Windows ni un coût d’inférence neuronale.

Données numériques et témoins par cas :
[`ablation-results.json`](../../benchmarks/synthdoc-c11/ablation-results.json).

## Persistance et limites

Sur un témoin avec BOM, CRLF et trois occurrences, la réouverture d’une
ancienne base sans preuves reproduit les vetos de géométrie native et de
nombre de membres. La nouvelle base enregistre les données fonctionnelles
bornées dans l’instantané déjà protégé et valide leurs bornes à la lecture.
Le dictionnaire de l’époque reproduit les groupes et leurs vetos. Le
dictionnaire courant peut modifier légitimement ces propositions après
publication ; il ne provoque plus à lui seul la perte artificielle de la
géométrie native. La version ancienne et les bases trop grandes restent
lisibles : les preuves facultatives non conservées sont indiquées comme
indisponibles, jamais comme une mesure de zéro. Le registre de diagnostic
C11 brut reste éphémère, sans réinférence. L’instantané n’ajoute ni journal
de texte ni nouvelle destination de données.

Le résultat ne ventile pas rétroactivement les exclusions du dossier réel.
Le nouvel agrégat peut désormais distinguer vetos globaux, vetos de membres,
exclusions d’interface et revue non éditable après aperçu. Il faut une
nouvelle analyse **locale** et l’agrégat seul pour mesurer l’effet sur le
pilote. Les rôles relationnels hors des constructions reconnues, les dates
manifestement ambiguës et les titulaires non établis restent prudents.
Aucune cible de décisions sur un dossier réel n’est revendiquée.

## Reproduction

```bash
cargo test --locked -p anonym-core --features nemo-c11,nemo-replay,identity-diagnostics \
  --lib --example c11_nominal_witness --test final_export_guard \
  --test pr57_group_confirmation --test s2_automatic_pseudonyms \
  --test repeated_mentions --test iban_malformed_field
cargo test --locked -p anonym-core --features nemo-c11,nemo-replay,identity-diagnostics \
  --lib paired_synthdoc_familial_c11_benchmark -- --nocapture
cargo test --locked -p anonym-service --lib s2_restart_restores_product_evidence
(cd apps/desktop && npm ci && npm test && npm run build)
```

Pour isoler l’ablation : appliquer le banc uniquement à R0 ; ajouter le
transport C11 en R1 ; appliquer la consolidation documentaire, les rôles
familiaux et la résolution locale en R2+R3 ; ajouter les changements de liens
et de groupes en R4+R5 ; terminer avec les champs documentaires en R6. La
persistance et le diagnostic sont évalués à part. Employer un répertoire
Cargo isolé ou forcer la recompilation entre checkouts. Les anciens
benchmarks et leurs oracles restent présents. Les cas historiques ignorés
n’ont pas été transformés en succès. Le test de redémarrage Linux passe
par le magasin réel avec le protecteur de test : il ne qualifie pas DPAPI
ou WebView2 sous Windows.
