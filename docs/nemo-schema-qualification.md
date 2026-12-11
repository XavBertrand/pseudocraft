# Qualification expérimentale GLiNER2 : S0, S1 et S2

**Protocole uniquement. Campagne non lancée.** M8, le schéma neuronal de
production, les politiques NeMo et PseudoCraft, le seuil, les gardes et les
annotations ne changent pas. Ne pas lancer le corpus ni utiliser la partition
indépendante avant accord. Préparer sur `integration/nemo-next`; épingler le
SHA exact des outils finaux avant la première capture.

## Entrées gelées

- Schémas approuvés : `PseudoCraft-S0-S1-S2.json`, SHA-256
  `a643882324dfe71d122b015cb03098b3ed22e4cb428a16a73ffc188218090e8f`. S0 =
  65 labels historiques ; S1 = 68 (+ `full_name`, `middle_name`, `iban`) ;
  S2 = 54 (42 Fastino et 12 compléments). Comparer l'ordre natif et l'ordre
  effectif après alias ; ne pas réordonner les listes.
- GLiNER2 2.1.0, FP32, `fastino/gliner2-privacy-filter-PII-multi` révision
  `59894c087cb2923b01f337d4ee72f6ff84d5bdd6` ; [manifeste du pack](../tools/nemo-compatible/gliner2-native-pack.json).
  ONNX Runtime 1.24.3 ; épingler les empreintes des bibliothèques effectivement
  chargées. Qwen désactivé. Seuil 0,30 ; fenêtre native de 128 mots avec 32 de
  recouvrement, pas de NER plat. Aucun réseau après provisionnement.
- [Corpus juridique synthétique](../benchmarks/legal-fr-synth/README.md),
  manifeste SHA-256
  `b22fe39de5ffaf3465e0eef04e6e1cc712689320b8ffe221ff4f51c408d87956`.
  Commencer par les 22 paires DEV (textes et annotations vérifiés sélectivement).
  Témoins synthétiques ciblés à part. VAL à un jalon distinct ; QUAL n'est pas
  ouvert. Ne pas utiliser `corpus.py build/check` pour préparer DEV seul :
  le générateur général ouvre aussi les autres partitions. Lire directement
  `sources/dev.json`, appeler `corpus.parse(row, "dev")`, vérifier les SHA du
  manifeste et ne jamais injecter les annotations dans le moteur.

## Prévol sans inférence

Le CLI natif accepte `TOKENIZER INPUT OUTPUT [GRAPH_DIR ORT_LIB]`. **Omettre**
les deux derniers arguments : ce chemin ne construit pas le runtime ONNX ;
`nemo-no-llm`, lui, charge toujours GLiNER2. Préparer un JSON par document
avec `docs: [texte]` et trois entrées dans `cases`, chacune avec `labels`
du schéma gelé et `inference_batch_size: 32`. Procéder par document pour
représenter le padding du produit. Épingler formes et padding par lot,
empreintes du tokenizer, indices mots/sous-tokens, masques et offsets.
Le préfixe mesuré était 274/285/239 tokens et le maximum 509/520/474
(S0/S1/S2, 61 fenêtres DEV). Ce ne sont ni des chronos ni une qualification
du runtime.

Préparation reproductible depuis la racine (aucun modèle ni tokenizer requis
pour cette première commande) :

```sh
python3 tools/nemo-compatible/experiments/prepare_schema_dev.py --verify-only
python3 tools/nemo-compatible/experiments/prepare_schema_dev.py --out /tmp/pc-schema-dev
CLI=tools/nemo-compatible/rust/target/release/nemo-gliner2-qualification
# TOKENIZER : fichier local issu du pack, après vérification de son empreinte.
for file in /tmp/pc-schema-dev/*.input.json; do
  "$CLI" "$TOKENIZER" "$file" "${file%.input.json}.prep.json"
done
```

Le CLI se construit à l'avance par `cargo build --offline --locked --release
--manifest-path tools/nemo-compatible/rust/Cargo.toml` après provisionnement
des dépendances. Les sorties de tokenisation restent locales.

**S1 >512 :** vérifier DEV-01 (520), DEV-03 (519), DEV-05 (513) à nouveau.
Contrôler le dernier vrai mot, le point synthétique et l'ancrage en UTF-8.
Vérifier sur témoin déterministe le candidat terminal et le rejet d'un
intervalle qui dépasserait la source. À la campagne, contrôler les formes
et masques *effectivement* passés à ORT, ainsi que l'encodeur et la tête
sur ces fenêtres. Aucun plafond ajouté à 512. Une absence de candidat
n'est pas à elle seule une preuve de troncature.

## Capture et rejeu de qualification

Procédure et limites : [capture des têtes](nemo-gliner2-raw-capture.md). Les
captures expérimentales sont séparées de P1. Une capture par document,
schéma et backend : les représentations changent avec les labels, on ne
peut pas obtenir S2 à partir des logits de S0. Figer les deux sorties FP32
de la tête avant count-gating, seuil Rust, ancrage et déduplication, y compris
les fenêtres où le count n'admet rien. Conserver métadonnées et empreintes
dans l'enveloppe chiffrée locale. Tester l'égalité des bits, les refus de
fichier incomplet, autre source, métadonnées altérées et mauvais domaine.
Les captures contiennent des données dérivées : aucun texte privé, offset,
logit ou artefact privé sur GitHub.

| Étage | Comparaison |
| --- | --- |
| Prétraitement | Même source/fenêtres ; seuls ordre des labels, tokens et formes de lot varient. |
| Détection native | Candidats et spans natifs, qualité du label et du bornage, y compris `full_name` et `middle_name`. |
| Admission et N6 | Politique gelée ; tracer séparément admission, rejets, conflits, coalescence et décision de réconciliation. |
| Mapping et produit | Première passe avec mapping actuel ; propositions de mapping seulement à blanc, à capture identique. Compter identité, revue et protections réelles séparément. |
| Export | Seulement export effectivement observé après vraies décisions applicables et garde inchangé. Pas de choix inventé ou d'autorisation d'export attribuée au rejeu. Restauration octet pour octet si un export a vraiment lieu. |

**Pare-feu regex :** comparer exactement les détections, bornes, catégories,
provenance et routes avant réconciliation. Les six règles NeMo (courriel,
carte, IPv4, IPv6, MAC, URL), le NIR, l'IBAN et les autres règles
indépendantes applicables de PseudoCraft ne prennent pas leurs paramètres
du bras neuronal. Exiger S0 par défaut = S0 explicite ; un alias
`ip_address` ou `payment_card` n'autorise la suppression d'aucune règle.

## Mesures et critères d'arrêt

Par document, famille et label : exactitude du label et des bornes, couverture
complète/partielle/nulle, erreurs face aux négatifs, références métier
préservées, résidus critiques, obligations de revue, fusions/scissions
d'identité confirmées, blocages et non-évalués. Rapporter les dénominateurs et
identifier l'étage responsable. Sans annotation pertinente : **non évalué**.
« Candidat », « protection proposée », « revue disponible », « export bloqué »
et « protection observée dans l'export » sont des mesures distinctes.

Contrôler la qualité **effective S0**, et non la seule présence du label,
pour `ssn`, `age`, `nationality`, `place_name`, `religious_belief`,
`political_view`, `sexuality`, `race_ethnicity`. Distinguer identifiant,
quasi-identifiant et attribut confidentiel explicitement attribué. Distinguer
âge et durée, nationalité et pays cité, lieu privé et lieu public, attribut
et mention générique. Ne déduire aucun attribut du nom ou du lieu. Ne pas
modifier les annotations pour compléter ces catégories.

CPU forcé d'abord ; CUDA séparément seulement avec backend effectivement
mesuré et sans repli silencieux. Consigner matériel, OS, pilote, version,
threads, tailles utiles/paddées, fenêtres, repli et reprise. Comparer à
lots équivalents quand possible ; distinguer ouverture/échauffement, traitement
chaud, encodeur, tête, décodage, coût de capture, N6 et produit. Rapporter
médiane, dispersion et RAM/VRAM. Le proxy Σ B×T² ne prouve pas une accélération.

Pas de lancement avant résolution du blocage produit, qualification Windows
CPU-only, séparation des regex et rejeu éprouvé sans modèle sur synthétique.
Arrêt du bras en cas de troncature, repli non maîtrisé, capture/rejeu non
fidèles, perte d'une protection indépendante, fuite critique ou restauration
non exacte. Pas de bénéfice revendiqué à partir d'un document bloqué ou d'une
revue obligatoire non résolue. Demander l'accord avant la campagne, et
séparément avant toute activation métier ou accès à QUAL.
