# Diagnostic local PDFium et tableaux (M6C.4)

Cet outil de développement laisse l’admission native, la projection,
l’OCR, la pseudonymisation et les exports de production inchangés.
Il ouvre le PDF uniquement via le worker Windows PDFium confiné LPAC,
avec les vérifications et limites du broker. Il n’existe pas de mode
PDFium non confiné : une indisponibilité du worker ou un refus n’est
pas transformé en succès.

## Depuis Windows x64

Utiliser le code de la même branche pour compiler l’exemple et le worker.
Prérequis de compilation : Rust 1.95.0 avec cible MSVC x64, outils de
compilation Visual Studio et, pour préparer l’archive PDFium, Python 3.
Le diagnostic ne démarre pas le desktop et ne charge aucun modèle OCR
ou GLiNER. Aucun droit administrateur n’est demandé.

Dans PowerShell, à la racine du dépôt :

```powershell
$ErrorActionPreference = 'Stop'
$target = 'x86_64-pc-windows-msvc'
$root = (Get-Location).Path
$scratch = Join-Path $env:LOCALAPPDATA ('PseudoCraft-Geometry-' + [guid]::NewGuid().ToString('N'))
New-Item -ItemType Directory -Path $scratch | Out-Null
$wheel = Join-Path $scratch 'pypdfium2-5.15.2-py3-none-win_amd64.whl'
$assets = Join-Path $scratch 'assets'

# Seul téléchargement : la bibliothèque publique épinglée. Aucun PDF n’est envoyé.
Invoke-WebRequest -Uri 'https://files.pythonhosted.org/packages/fe/7f/8aa446529fa14523e5c18f89e823afc95526689f76a75efe68a82a10d850/pypdfium2-5.15.2-py3-none-win_amd64.whl' -OutFile $wheel -TimeoutSec 60
py -3 research/pdf-compat/pdfium-worker/windows_asset.py $wheel $assets
if ($LASTEXITCODE -ne 0) { throw 'Échec de la préparation PDFium' }

$workerTarget = Join-Path $root 'target/geometry-pdfium-worker'
$previousRustFlags = $env:RUSTFLAGS
try {
    $env:RUSTFLAGS = '-C target-feature=+crt-static'
    cargo build --locked --release --target $target --target-dir $workerTarget --manifest-path crates/pdfium-worker/Cargo.toml --features windows-confined
    if ($LASTEXITCODE -ne 0) { throw 'Échec de la compilation du worker' }
} finally {
    $env:RUSTFLAGS = $previousRustFlags
}
$worker = Join-Path $assets 'pseudocraft-pdfium-worker.exe'
Copy-Item -LiteralPath (Join-Path $workerTarget "$target/release/pseudocraft-pdfium-worker.exe") -Destination $worker
$env:PSEUDOCRAFT_PDFIUM_WORKER_SHA256 = (Get-FileHash -LiteralPath $worker -Algorithm SHA256).Hash.ToLowerInvariant()

$appTarget = Join-Path $root 'target/geometry-diagnostic'
cargo build --locked --release --target $target --target-dir $appTarget -p anonym-service --features ocr-preview --example pdfium_geometry_diagnostic
if ($LASTEXITCODE -ne 0) { throw 'Échec de la compilation du diagnostic' }
$diagnostic = Join-Path $appTarget "$target/release/examples/pdfium_geometry_diagnostic.exe"
```

Le script `windows_asset.py` vérifie les empreintes et tailles avant de
préparer le DLL et ses notices. Le SHA-256 du worker compilé localement est
épinglé lors de la compilation du diagnostic ; changer de worker impose
de reconstruire le diagnostic. Ne jamais substituer un DLL ou un worker
téléchargé sans vérification. Pas d’exécutable distribué avec cette PR.

## Exécuter localement

```powershell
# Renseigner une copie de travail locale ; ne pas utiliser de répertoire synchronisé.
$pdf = 'C:\chemin-prive\document.pdf'

# Comptages uniquement. Aucun fichier de rapport n’est créé.
& $diagnostic --pdf $pdf --assets $assets

# Facultatif et hors CI : fichier Markdown NON PSEUDONYMISÉ, créé sous un nouveau nom.
$report = Join-Path $scratch 'diagnostic-local.md'
& $diagnostic --pdf $pdf --assets $assets --markdown $report
```

Le stdout contient une seule ligne JSON agrégée, sans chemin, texte, valeurs,
empreinte du document ni géométrie détaillée. `status: "ok"` signifie que
l’invocation a abouti, pas que toutes les pages ou toutes les tables sont
qualifiées. Chaque page déclare son type observé, son état
`structured` (association candidate), `literal` (fragments non structurés) ou
`unavailable`, la présence de texte non qualifié, les fragments écartés et les
comptages d’éléments. `elapsed_us` mesure la durée murale de la demande au
diagnostic et non le temps CPU. `peak_working_set_bytes`, `cpu_user_us`
et `cpu_kernel_us` mesurent uniquement le processus du diagnostic, du
démarrage à la fin de la demande, hors processus enfants LPAC. Les champs
sont `null` si l’API système échoue. Voir [mémoire du processus](https://learn.microsoft.com/en-us/windows/win32/api/psapi/nf-psapi-getprocessmemoryinfo)
et [temps CPU du processus](https://learn.microsoft.com/en-us/windows/win32/api/processthreadsapi/nf-processthreadsapi-getprocesstimes).
Une erreur globale utilise uniquement un
code statique et un code retour non nul : `invalid_pdf_source` (entrée
non admissible), `worker_unavailable` (épinglage, confinement, taille,
délai ou refus du worker), `invalid_worker_response` (données IPC
incohérentes) ou `diagnostic_text_budget` (limite de transcription),
notamment. Ces codes ne contiennent aucune donnée du PDF.

Le Markdown est une **transcription locale non pseudonymisée et potentiellement
incomplète**. Il n’est jamais écrit dans stdout, stderr ou dans un artefact CI
par cet outil. Le mode refuse les principaux environnements CI, les
destinations sous une arborescence Git détectée, les chemins non locaux,
les composants de redirection et les fichiers existants. Un seul fichier
explicitement demandé est créé. Choisir un dossier local hors dépôt et
hors synchronisation, sans partage, et supprimer le rapport après analyse
si sa conservation n’est pas nécessaire. La géométrie ne garantit pas
la confidentialité du contenu. En cas d’erreur `output_incomplete` (par
exemple disque plein), vérifier et supprimer le fichier partiel à
l’emplacement que vous avez choisi.

Le rendu conserve les fusions et les cellules inconnues : l’inventaire
Markdown de chaque grille donne ligne, colonne, dimensions en cellules,
état et texte. Les positions sont affichées à partir de 1 ; les
indices JSON de page partent de 0. Le texte effectivement reconnu et
non attribué reste dans « Fragments sans cellule ». L’outil vérifie que
chaque fragment reconnu apparaît exactement une fois, même si deux
occurrences ont le même texte. Une cellule inconnue n’est pas affirmée
vide. Les caractères de contrôle sont visuellement neutralisés et les
caractères de syntaxe échappés : ne pas traiter le Markdown de diagnostic
comme une projection réversible ou un export de production.

### WSL

Depuis WSL, à la racine du dépôt :

```bash
./scripts/build-geometry-diagnostic-windows-from-wsl.sh

# Utiliser le chemin imprimé par la compilation ; exemples avec espaces :
build='/mnt/c/Users/Moi/AppData/Local/PseudoCraft/geometry-diagnostic/build.EXEMPLE'
pdf='/mnt/c/Users/Moi/Documents privés/exemple.pdf'
./scripts/run-geometry-diagnostic-from-wsl.sh --build-dir "$build" --pdf "$pdf"

# Facultatif et hors CI : compte rendu LOCAL, EN CLAIR, sous un nom nouveau.
# Choisir un dossier local hors dépôt Git, hors partage et hors synchronisation.
report='/mnt/c/Users/Moi/Documents privés/diagnostic-exemple.md'
./scripts/run-geometry-diagnostic-from-wsl.sh --build-dir "$build" --pdf "$pdf" --markdown "$report"
```

Le script construit le **binaire Windows MSVC**, pas Tauri, Node.js ou
npm. Il copie uniquement les fichiers du commit Git courant vers un
instantané temporaire Windows ; les modifications non commitées et
les documents non suivis ne sont pas copiés. Le dossier affiché
contient l’exécutable et ses assets vérifiés ; les sources temporaires
sont supprimées ensuite. Le lanceur vérifie `SHA256SUMS` en utilisant
la liste fixe des trois fichiers connus ; ce manifeste local détecte
une corruption accidentelle, ce n’est ni une signature ni un
remplacement des empreintes contrôlées par le broker Windows. Utiliser
uniquement un build que vous avez compilé vous-même. Prérequis :
`git`, `tar`, `wslpath`, `sha256sum` sous WSL,
`pwsh.exe` (PowerShell 7.4+ x64), Rust 1.95.0 MSVC x64 et Visual
Studio Build Tools configurés côté Windows, ainsi que Python 3.11+.
Si nécessaire, passer `--python-exe 'C:\Users\Moi\Python311\python.exe'`
au script de compilation. Pour réutiliser le wheel public déjà
téléchargé, passer son chemin local Windows ou WSL avec `--wheel` :
son nom, son empreinte et son contenu restent vérifiés.

Le lanceur transmet uniquement des chemins au diagnostic Windows ;
il ne copie pas le PDF et ne transforme pas le compte rendu. Le PDF
et l’éventuel rapport doivent se trouver sur un volume Windows local
monté dans WSL (par exemple sous `/mnt/c/`). Les chemins WSL natifs
et les chemins UNC, dont les partages `\\wsl.localhost\…`, ne sont
pas un moyen de contourner cette vérification. La règle de création
sous un nouveau nom, sans écrasement, est appliquée par le binaire
Windows. L’interopérabilité WSL n’est pas une autre voie de confinement.
Un binaire Linux natif ne traite aucun PDF sur ce parcours.

## Rejouer les tests

```powershell
cargo test --locked -p anonym-service --features ocr-preview --example pdfium_geometry_diagnostic
```

Les tests de rendu/partition utilisent des fragments synthétiques ; les
tests Windows vérifient en plus les collisions de noms, les liens durs
existants, le refus Git et la création sans remplacement. Ces tests
ne remplacent pas la qualification du worker Windows avec la DLL
épinglée et les épreuves LPAC. Les mesures de fidélité sur corpus synthétique
ne justifient pas de publier des rapports sur des documents privés.
