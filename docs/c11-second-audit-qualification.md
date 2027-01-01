# Deuxième audit Astra • Qualification documentaire C11

Comparaison appariée, sans modèle ni dossier privé. Références `d0ea6dc`,
`c7ecdf0` et `6289d4a81ec665adc64d07074d19657a0aa70e70`. Le candidat est
la révision contenant ce rapport. Aucun seuil neuronal, poids N0/C11,
ordre de requêtes S2 ou oracle existant modifié. VAL et TEST non consultés.
Aucun merge ni lancement d'une CI complète.

## Mesure sur le dossier familial fictif

Le témoin combine filiations, homonymes, rôles, citations, négation,
sauts de ligne, renvois de pièces, adresse, contact, date et matricule.
Trois ordres de paragraphes et une inversion des observations avant
leur tri canonique ont donné les mêmes comptes (hors temps) pour chaque
version. Le tri est exigé par le contrat des entités finales. Ce rejeu
mesure le traitement des **sorties injectées** ; les tests de reconstruction
séparés injectent aussi des candidats natifs C11 avant S2.

| Version | Sensibles attendues | Couvertes | Faux positifs sur plages à préserver | Attributions nominales évaluées | Fusions abusives observées | Fragmentations des automatiques | Groupes confirmables | Lignes individuelles initiales | Actions avec oracle de pureté | Plages finales supplémentaires | Restauration exacte | Rust ms, médiane |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---|---:|
| d0ea6dc | 30 | 30 | 7 | 15 | 0 | 0 | 1 | 19 | 18 | 2 | oui | 23.0 |
| c7ecdf0 | 30 | 30 | 7 | 15 | 0 | 0 | 1 | 19 | 18 | 2 | oui | 32.6 |
| 6289d4a | 30 | 30 | 6 | 16 | 0 | 0 | 0 | 17 | 17 | 2 | oui | 45.9 |
| Candidat | 30 | 30 | 0 | 19 | 0 | 0 | 0 | 8 | 8 | 1 | oui | 31.4 |

La simulation d'export applique les choix neutres aux lignes en attente :
elle vérifie la couverture et la restauration, pas une décision humaine
ni une attribution fiable pour un cas ambigu. Les plages finales
supplémentaires sont un différentiel de géométrie, pas du temps passé
par l'utilisateur. La mesure Rust provient de trois passes amorcées
en build non optimisé. Elle n'inclut ni l'inférence ni WebView2.

Un témoin distinct (3 ancres complètes, 100 reprises corroborées et
5 occurrences ambigües) valide les 100 attributions de reprises, les
5 abstentions, la preuve de l'ancre utilisée et la restauration exacte.
Sans civilité probante ou avec un autre titulaire compatible ou
indéterminé, il n'y a pas d'automaticité ajoutée. Aucune mesure de gestes
réels chez un utilisateur n'est disponible ; les tests DOM exercent
confirmation, annulation et cas de propositions concurrentes.

## Conformité et limites

| Demande | Implémenté et vérifié | Limite restante |
|---|---|---|
| P0, familles | Ensembles compatibles, incompatibles et indéterminés à partir d'ancres réelles. Des civilités écrites peuvent départager père et filles, pas père et fils de même civilité. Les rôles explicites peuvent corroborer, pas écarter arbitrairement un titulaire. Une occurrence ambigüe n'empêche pas les autres attributions. Vetos pour homonymie complète, conflit prénom/patronyme et titulaire au titre inconnu. | Pas de registre exhaustif des personnes : seules les preuves du texte disponible sont prises en compte. Deux titulaires réellement possibles restent en revue ; une graphie identique n'est pas une fusion. |
| P0, frontières | Candidat de nom prouvé + clitique analysé sur les caractères adjacents. Le défaut d'une plage qui s'arrête sur le n de n’obtiendra est testé jusqu'aux octets exportés et restaurés. Cas contrastés pour apostrophes de vrais noms, ponctuation, coordinations et hypothèses concurrentes. | Pas d'analyseur syntaxique général. Les élisions ou bornes équivoques ne sont pas corrigées à l'aveugle. |
| P0, civilités | Géométrie partagée, NBSP/NNBSP, LF/CRLF simple, variantes longues et abrégées. Pas d'assimilation d'une colonne, d'une liste ou d'un saut de paragraphe à un retour de mise en page. | Un retour à la ligne n'établit jamais à lui seul un titulaire. Une coupure à l'intérieur d'un nom sans preuve nominale reste en protection/revue. |
| P1, langage juridique | Fragments et fonctions bornés dans des constructions institutionnelles, y compris à cheval sur un retour de ligne plausible. Le contrôle final distingue preuve de fonction et nom homographe ; une reprise nominative non certifiée reste protégée. | Reconnaissance contextuelle, pas de stoplist ou de grammaire générale admettant toutes les formulations juridiques. |
| P1, JSON | `chosen_candidate_index` et ID réel distincts et résolus depuis le plan Rust validé ; 1 renvoie 37 pour [12, 37, 54]. Les références de portée restent locales. Les liens de reconstruction et les traces du garde sont conservés. | Le diagnostic ne prouve pas une publication réussie. La trace avancée contient des positions et reste sur le poste local. |
| P1, preuves | L'attribution automatique familiale éligible expose la géométrie de l'ancre réellement utilisée, un identifiant opaque de groupe, la forme nominale et des compteurs/motifs bornés. Les vetos membre/groupe et les étapes non enregistrées restent explicites. | Pas de journal exhaustif de tous les chemins historiques ni de chaque candidat rejeté. Aucun texte, alias ou empreinte lexicale. |
| P1, charge affichée | Les mentions du plan, les substitutions auto, la couverture des propositions, les sélections explicites, ambiguïtés et vérifications sont distinctes. Les groupes qui se chevauchent ne sont pas crédités en double. | Estimation sur l'état affiché, pas des gestes ni une autorisation d'export ; l'UI ne mesure pas l'effort de lecture. |
| P2, non-régression | 139 tests Rust sans modèle et 126 frontend. Quatre tests de la trace Rust (module réel, workspace simulé), Vite et contrôle des commandes/capacités Tauri. | Windows/WebView2, M7, vraie inférence C11, DEV et dossier pilote non qualifiés ici. La cible <50 ou <20 sur le pilote n'est pas mesurée. |

## Reproduire

```bash
cargo test --locked -p anonym-core --features nemo-c11,nemo-replay,identity-diagnostics --lib
cargo run --locked -p anonym-core --features identity-diagnostics --example c11_nominal_witness
cd apps/desktop && npm ci && npm test && npm run build && npm run check:tauri
```

Sous WSL, reconstruire le portable sur la branche C11 avec
`git pull --ff-only && bash scripts/build-portable-windows-from-wsl.sh`.
Conserver le pack ONNX. Pour une comparaison locale, relancer une
nouvelle analyse avec même document, même moteur, même profil et même
historique de départ. Ne partager que le JSON agrégé, pas la trace
avancée ni un texte provenant du dossier.
