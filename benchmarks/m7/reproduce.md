# Reproduire M7 sous WSL et Windows

Depuis la racine du dépôt, partir du commit voulu et noter `git rev-parse HEAD`.
Rust 1.95 ; outils de préparation Python 3.12 isolés. Aucune dépendance
Python dans l’application. Mettre corpus, modèles et rapports hors de Git.
Préparer uniquement des corpus publics autorisés sur les runners ; les documents
privés restent locaux. Démarrer chaque mesure dans un nouveau processus.

## WSL x64

Le script de campagne prépare les ressources publiques épinglées, vérifie les
empreintes, fait tourner PseudoCraft et Presidio et produit les rapports
agrégés. Il ne distribue pas de binaire.

```bash
export RUNNER_TEMP="$(mktemp -d)"
export M7_CAMPAIGN_PROFILE=baseline   # 3 143 textes ; full = partition FR étendue
python3.12 -m venv "$RUNNER_TEMP/venv"
. "$RUNNER_TEMP/venv/bin/activate"
bash scripts/run-m7-campaign.sh
ls "$RUNNER_TEMP/m7-campaign-reports"
```

Pour isoler l’inférence hors ligne après provisionnement, réutiliser le
[runner Rust](README.md#exécuter-depuis-le-dépôt) et lui passer le modèle
local vérifié, `libonnxruntime.so.1.24.3` épinglé, puis le corpus déjà
préparé. Le script de campagne est prévu pour un répertoire de résultats neuf ;
son espace transitoire est supprimé après la passe. Pour garder la matérialisation
publique et chiffrer ses catégories omises hors ligne, suivre
[la procédure d’ingestion explicite](README.md#campagnes-externes).

## Windows 11 natif, PowerShell 7 x64

Installer Rust MSVC 1.95, Visual Studio Build Tools x64 et Python 3.12 dans
l’environnement de développement. Extraire les poids GLiNER de la
[release manifestée](../../tools/m3b/model-release.json) dans un dossier
local ; la bibliothèque `onnxruntime.dll` doit correspondre au
[manifeste Windows](../../tools/m2/runtime-assets.json). Le chargeur
vérifie les ressources avant l’inférence. Ne pas utiliser une DLL copiée
depuis un runtime non épinglé.

```powershell
$work = Join-Path $env:TEMP ('pseudocraft-m7-' + [guid]::NewGuid().ToString('N'))
New-Item -ItemType Directory -Path $work | Out-Null
py -3.12 -m venv (Join-Path $work 'venv')
$python = Join-Path $work 'venv/Scripts/python.exe'
& $python -m pip install 'pyarrow==26.0.1' -r benchmarks/m7/presidio-requirements.txt
$corpus = Join-Path $work 'corpus.json'
$stats = Join-Path $work 'corpus-stats.json'
& $python benchmarks/m7/external_corpora.py --fetch --datasets gretel-fr-finance fr-pii-bench openpii-fr --profile baseline --cache (Join-Path $work 'cache') --output $corpus --stats $stats
$pc = Join-Path $work 'pseudocraft.json'
$ps = Join-Path $work 'presidio-spans.json'
# $modelDir et $ortDll sont les chemins vérifiés ci-dessus.
cargo +1.95.0-x86_64-pc-windows-msvc run --release --locked -p anonym-core --features native --example m7_qualification -- run full $corpus $modelDir $ortDll $pc (Join-Path $work 'pseudocraft.md')
& $python benchmarks/m7/presidio_fr.py $corpus $ps
& $python benchmarks/m7/compare_engines.py --corpus $corpus --pseudocraft $pc --presidio $ps --json (Join-Path $work 'comparison.json') --markdown (Join-Path $work 'comparison.md')
& $python benchmarks/m7/residual_impact.py --report $pc --metadata $stats --json (Join-Path $work 'impact.json') --markdown (Join-Path $work 'impact.md')
```

Arrêter à la première commande en échec. Conserver les rapports agrégés
souhaités et retirer les intermédiaires, notamment `presidio-spans.json`.
Pour une comparaison de commits, rejouer sur les **mêmes octets** de corpus
et le même système puis lancer `m7_qualification -- compare` avec les
deux fichiers JSON PseudoCraft. Pour reproduire les 96 textes CI, adopter
`--profile pr --datasets gretel-fr-finance fr-pii-bench`.

Le banc PDF suit [la procédure native Windows LPAC](pdf-e2e.md). La voie WSL
ne se substitue jamais à ce worker ; ses résultats TXT ne qualifient ni
LPAC ni l’OCR. Les deux rapports d’environnement doivent rester distincts.

## Reprendre la campagne externe par corpus dans GitHub Actions

Ouvrir **M7 · Campagne externe et Presidio** et lancer le workflow sur la
branche à mesurer. Garder `profile=baseline` pour retrouver les mêmes
échantillons de 443, 300 et 2 400 textes :

- `dataset=separate` crée trois jobs indépendants. Un échec ne stoppe pas
  les deux autres jobs. Chaque job archive ses rapports agrégés déjà
  écrits, y compris si une étape suivante échoue.
- Pour ne reprendre qu’un corpus, utiliser **Re-run failed jobs** ou
  sélectionner explicitement le corpus et conserver la même révision et
  le même profil. Vérifier les empreintes des modèles et les identifiants
  de corpus avant de confronter les résultats.
- `dataset=combined` conserve le comportement de la campagne automatique.
  Les corpus seuls suivent la même sélection déterministe, mais ont une
  empreinte globale et des coûts de chargement différents. N’additionner
  ni les pics mémoire ni les quantiles de temps.

Seuls les rapports agrégés sont archivés. Un runner interrompu avant
l’écriture d’un rapport ne peut pas produire ce rapport ; les rapports des
autres jobs restent disponibles. La relance ne contourne ni une erreur
d’intégrité ni la validation des empreintes.
