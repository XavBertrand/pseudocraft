# Core V2.1 : suivre l'admission métier

Le point zéro est le socle qualifié : 555 correspondances exactes sur 692,
530 mentions critiques intégralement couvertes sur 545, 373 invariants
intersectés et 1 032 lignes en revue. La comparaison historique appariée
compte 766 lignes en revue pour les mêmes six dossiers.

La loss reste figée :
`20 × FN exacts + 4 × FP exacts + 8 × invariants intersectés + lignes en revue`.
Le socle vaut 8 664 et S2 historique 5 438. La loss mesure les candidats
avant revue, pas la confidentialité d'un export. Tout recul de couverture
critique par occurrence bloque une évolution, même si sa loss diminue.
Les contributions des protections indépendantes doivent être vérifiées à
part ; le petit nombre de regex natives NeMo capturées ne constitue pas un
inventaire complet de ces protections.

## Reproduire et lire

```bash
python3 -B benchmarks/core-v2/run.py
cargo run --release --offline --locked --manifest-path tools/engine-v2-bench/Cargo.toml -- \
  compare target/core-v2/corpus target/core-v2/s2-acceptance-v2.json \
  > target/core-v2/benchmark.json
```

Le premier appel utilise la capture figée et génère le corpus reproductible.
L'appel direct affiche le tableau dans le terminal (stderr), tout en gardant
le rapport JSON sur stdout. `convergence` contient le total et chacun des six
dossiers, les composantes de loss, les lignes de revue, la densité pour 1 000
mots et les écarts par rapport au socle et à S2. Un pourcentage négatif
correspond à une augmentation de charge. Les dénominateurs viennent du
manifeste du corpus ; une référence à zéro ou indisponible donne `null`.

Les catégories multiples ont un compartiment dédié : une ligne n'est pas
comptée plusieurs fois. Le motif, la catégorie et le nombre de véritables
décisions ou de gestes restent `null` lorsqu'aucune action humaine distincte
n'est modélisée ou constatée. Une ligne en revue ne prouve ni un clic, ni un
arbitrage humain distinct.

Les preuves natives (y compris les alternatives non retenues) sont accessibles
via le registre fourni au moteur. Elles ne suffisent pas à créer un candidat.
Le benchmark lit maintenant les catégories et le statut effectifs fournis par
Core V2 ; l'oracle intervient seulement après l'analyse. Le rapport liste les
éventuelles pertes d'octets couverts par occurrence critique, en référence au
socle. Ces données et positions ne concernent que les six dossiers fictifs.

| Étape | Loss | Lignes en revue | Couverture critique |
|---|---:|---:|---:|
| Socle figé | 8 664 | 1 032 | 530/545 |
| Historique S2 apparié | 5 438 | 766 | 530/545 |
| Préparation V2.1 (sans changement de politique) | 8 664 | 1 032 | 530/545 |

La préparation ne compte pas comme un essai d'optimisation : elle ne change
aucune admission ni proposition de protection. Les essais suivants se limitent
à cinq mécanismes significatifs, avec résultats conservés même en cas de rejet.
