# C11/S2 — Qualification locale de la réduction de revue

20 décembre 2026. Code mesuré `dcce46571d4963c81231e87c7fb8ba313ba0e6b4`, branche `research/pr57-gliner25-c11-local`. GLiNER 2.5 C11 FP32, S2 sans Qwen, zéro nouvelle inférence. Aucune fusion ou publication.

## Résultat

Le scénario Rust complet prescrit 168 décisions dans le mode itératif et 294 dans l'ablation qui saisit individuellement les mêmes rattachements. Les deux sorties sont identiques; les 537 substitutions se restaurent exactement après sérialisation et rechargement du dictionnaire. Le gain technique de 126 décisions (42,9 %) porte sur ce scénario commun. La cible de moins de 100 reste ouverte, ainsi que les cibles de 50 et 20. Les gestes WebView2 et la qualité sémantique complète restent à qualifier.

| Étape | Lignes | Personnes | Automatiques (métrique historique) | Groupes utilisables | Reprises | Borne initiale |
|---|---:|---:|---:|---:|---:|---:|
| Base | 487 | 406 | 7 | 9 | 36 | 460 |
| Jean-Dot précédent et prototype | 487 | 406 | 7 | 11 | 195 | 303 |
| Déclarations nominales | 487 | 406 | 7 | 13 | 322 | 178 |
| Dates et itération | 478 | 406 | 12 | 13 | 322 | 169 |
| Civilités et formes finales | 478 | 406 | 12 | 10 | 321 | 167 |

Cinq nouvelles substitutions automatiques protègent des dates de naissance explicitement contextualisées. Quatre faux positifs de date ou moyen de communication ont été supprimés. Les conflits de rôle sans proposition passent de 140 à 9. Huit reprises titrées rejoignent les deux titulaires existants après correction géométrique. Les deux groupes de prénoms couvrent 127 mentions et cinq formes complètes ou inversées deviennent proposables après création explicite.

## Référence et provenance

- Branche initiale `90543d8a8b51a802dff48f1db64d863c2b5315b6`. Les kits Jean-Dot étaient déjà appliqués dans les clones externes. Le patch source de `dc2c2989e486e25cc8e89b792d8ab962819614d4` a été intégré une fois dans la branche, puis les correctifs séparés en commits.
- Les trois binaires historiques `dec9b9344cac0327da42eb59870ed1058f074191`, `94370604b1f028eeade49207ccf1c27e71407d51`, `98303aaddd0f32909a69c8e53387faed6a6a4cd0` reproduisent les agrégats initiaux à l'identique. La capture scellée contient 1 637 observations uniques issues de 122 fenêtres. Empreintes du TXT, capture, exécutable d'acquisition, relecteurs, manifeste, ORT, dix composants du pack et graine commune vérifiées. Dictionnaire de départ neuf et déterministe.
- La référence de Jean-Dot contenait 493 lignes non relues. La lecture Codex a produit 493 annotations proposées avec bornes UTF-8 reconstruites et contrôlées par les identifiants de géométrie; après les suppressions, 484 lignes (387 titulaires proposés, 67 non nominales, 9 préservations, 21 ambiguïtés). Recensement lexical indépendant supplémentaire de 445 composants nominaux majeurs du texte source. Ce périmètre demeure partiel. Aucun verdict humain n'a été revendiqué.

## Confirmations et réversibilité

| Étape | Mentions restantes | Décisions cumulées itératives | Décisions cumulées individuelles |
|---|---:|---:|---:|
| Initial | 478 | 0 | 0 |
| Titulaire 1 | 373 | 1 | 1 |
| Titulaire 2 | 311 | 2 | 2 |
| Création 1 | 310 | 3 | 3 |
| Rattachement 1 | 288 | 4 | 25 |
| Forme complète | 287 | 5 | 26 |
| Création 2 | 286 | 6 | 27 |
| Rattachement 2 | 183 | 7 | 130 |
| Formes complètes/inversée | 179 | 8 | 134 |
| Autres confirmations | 155 | 13 | 139 |
| Décisions techniques individuelles | 0 | 168 | 294 |

La dernière transaction compte chacune des 155 décisions, même si le banc ne rend qu'un aperçu commun. Les masques individuels sur les mentions nominales non qualifiées préservent leur confidentialité; ils ne résolvent pas leur titulaire. La mesure ne représente donc pas une revue sémantiquement approuvée. Les 323 mentions volontairement rattachées et les six ancres automatiques nominales ont toutes une allocation effective avec un titulaire compatible avec la référence proposée. 39 843 paires distinctes et 14 113 paires de même titulaire sont cohérentes selon les identifiants de propriétaires effectifs; 0 fusion ou séparation erronée sur ces paires. Les 130 formes dérivées vérifiées dans les chaînes émises respectent leur rôle, dont cinq formes complètes ou inversées. Les 10 groupes utilisables initiaux sont purs selon la référence Codex enrichie. Le vérificateur historique marque deux propositions dynamiques à rôles mixtes comme incorrectes (il attend un rôle homogène); le contrôle des formes réellement émises réconcilie ces variantes sans modifier le vérificateur. Verdict sémantique externe nécessaire.

Les 445 composants nominaux indépendamment recensés sont couverts (445/445). Sur 480 anciennes plages à protéger, 472 sont intégralement couvertes; les huit autres comportent uniquement une civilité ou un séparateur blanc désormais conservé. Neuf plages proposées à la préservation sont encore touchées dans le scénario de protection intégrale. 54 des 58 autres mentions à titulaire proposé restent masquées de manière neutre. Les 155 décisions restantes nécessitent notamment la résolution des variantes familiales et professionnelles, la segmentation des mentions multiples et la qualification des 72 données non nominales restantes. Les données temporelles privées, les homonymies et les plages mixtes gardent leur protection. Le scénario valide l'inverse des 537 paires et le texte entier en mémoire; la persistance Windows/DPAPI reste à éprouver.

## Qualification indépendante DEV et tests

Sur les 340 documents DEV autorisés, le même évaluateur historique et la couche Silver169 v2 ont comparé les observations BASE GLiNER2.5 déjà acquises injectées dans le finaliseur C11. Pas de nouvelle acquisition ni d'accès aux réserves VAL/TEST. Deux statuts indisponibles et deux blocages produit restent comptés. 336 plans prêts dans les deux bras, 332 réécritures restaurées éligibles dans les deux bras, 1 928 → 1 904 lignes en revue, aucune nouvelle perte de couverture sur 480 cibles critiques de plan / 475 d'export appariées, aucune nouvelle violation des invariants obligatoires. Les lacunes historiques restent présentes (306/480 critiques couvertes dans les plans, 302/475 dans les exports). Ce contrôle sur observations BASE ne remplace pas une campagne du modèle fine-tuné C11 sur DEV.

Tests exécutés : Rust avec trois features C11, 354 réussis et 5 ignorés; Rust sans feature, 292 réussis et 2 ignorés; CLI 10 réussis; frontend 140 réussis, contrôle TypeScript réussi; vérificateurs Python 15 réussis. Clippy strict sur le core sans feature et sur lib/tests/CLI C11 réussi avec stable 1.100.1 (composant Clippy 1.95 absent localement). Le contrôle C11 tous exemples avec ce toolchain signale un lint de nommage dans l'oracle historique, conservé. Témoins contrastifs des homonymes, rôles locaux, liens périmés et révocation d'ancre, dates privées, moyens de communication, courriels indépendants et civilités ambiguës. Aucune validation Windows, benchmark de promotion complet ou CI de branche revendiquée.

## Reproduction locale

`~/dataset2/c11-mission-codex` conserve binaires, annotations, scénarios, bindings, traces et résultats détaillés. `~/dataset2/c11-reference-locale` conserve la capture originelle. Utiliser une nouvelle destination pour chaque rejeu. Avec `SOURCE` désignant le TXT exact vérifié :

```bash
SHA=dcce46571d4963c81231e87c7fb8ba313ba0e6b4
OUT="$HOME/dataset2/c11-mission-codex"
CAPTURE="$HOME/dataset2/c11-reference-locale/acquisition/capture.json"
SEED=$(python3 -c 'print("2a"*32)')
"$OUT/bin-$SHA" audit "$SOURCE" "$CAPTURE" "$OUT/report-reproduction.json" "$OUT/worksheet-reproduction.json" "$SEED" "$SHA"
"$OUT/bin-$SHA" scenario "$SOURCE" "$CAPTURE" "$OUT/scenario-final-complete.json" "$OUT/report-reproduction-scenario.json" "$OUT/trace-reproduction-scenario.json" "$SEED" "$SHA"
```

Reconstruction hors ligne sur le SHA indiqué : `C11_PILOT_BUILD_SHA="$SHA" cargo build --locked --offline --release -p anonym-core --features nemo-c11,nemo-replay,identity-diagnostics --example c11_pilot`. Les fichiers voisins `c11-mission-codex-agregats.json` et `c11-mission-codex-courbe.csv` contiennent les mesures partageables. Les scripts de reconstitution de la référence et les traces contenant les données personnelles restent hors Git. La décision de promouvoir le moteur demeure ouverte.
