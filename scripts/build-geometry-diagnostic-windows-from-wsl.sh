#!/usr/bin/env bash
# Build the Windows diagnostic without building Tauri or touching user PDFs.
set -euo pipefail

fail() { printf 'Erreur : %s\n' "$*" >&2; exit 1; }
usage() {
    printf 'Usage : %s [--m7-pdf-e2e] [--revision <commit>] [--python-exe <chemin Windows>] [--wheel <chemin local WSL ou Windows>]\n' "${0##*/}"
}

python_exe= wheel= probe=pdfium_geometry_diagnostic revision=
while (( $# )); do
    case $1 in
        -h|--help) usage; exit 0 ;;
        --m7-pdf-e2e) probe=m7_pdf_end_to_end; shift ;;
        --revision)
            [[ $# -ge 2 && -z $revision && -n $2 && $2 != --* ]] || fail 'Option --revision invalide.'
            revision=$2; shift 2 ;;
        --python-exe)
            [[ $# -ge 2 && -z $python_exe && -n $2 && $2 != --* ]] || fail 'Option --python-exe invalide.'
            python_exe=$2; shift 2 ;;
        --wheel)
            [[ $# -ge 2 && -z $wheel && -n $2 && $2 != --* ]] || fail 'Option --wheel invalide.'
            wheel=$2; shift 2 ;;
        *) usage >&2; fail 'Option inconnue.' ;;
    esac
done

[[ -n ${WSL_DISTRO_NAME:-} ]] || fail 'Exécutez ce script depuis WSL.'
for tool in git tar wslpath mktemp sha256sum pwsh.exe; do
    command -v "$tool" >/dev/null || fail "Outil absent : $tool. PowerShell 7.4+ x64 doit être accessible via pwsh.exe."
done

cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.."
root=$(pwd -P)
tool_head=$(git rev-parse --verify HEAD)
if [[ -n $revision && $probe != m7_pdf_end_to_end ]]; then fail '--revision exige --m7-pdf-e2e.'; fi
if [[ $probe == m7_pdf_end_to_end && -z $revision ]]; then
    fail 'Le banc de qualification isolé exige --revision avec le SHA de production.'
fi
head=$(git rev-parse --verify --end-of-options "${revision:-HEAD}^{commit}") || fail 'Révision Git illisible.'
git cat-file -e "$head:crates/anonym-service/examples/pdfium_geometry_diagnostic.rs" ||
    fail 'La révision Git doit contenir le diagnostic M6C.4.'
source_tree=$(git rev-parse "$head^{tree}")
if [[ $probe == m7_pdf_end_to_end ]]; then
    case "$head:$source_tree" in
        28e0d09f5611104b5783a67bf12701eefac2dcb9:20c118d82437e6dc94d560d91396b5f1fc74c12c|\
        0cab16cfbcd3b96280a62de74658efaf439ac521:13d94f0aa43df4106bdf959cd71c21662c8540da) ;;
        *) fail 'Ce banc est qualifié uniquement pour les deux instantanés M7.2/M7.2.1 épinglés.' ;;
    esac
fi

winpath() {
    local value=$1 result
    [[ $value != '\\'* && $value != '//'* ]] || return 1
    if [[ $value =~ ^[[:alpha:]]:\\ ]]; then
        result=$value
    else
        result=$(wslpath -aw "$value" 2>/dev/null) || return 1
        result=${result%$'\r'}
    fi
    [[ $result =~ ^[[:alpha:]]:\\ ]] || return 1
    printf '%s' "$result"
}
if [[ -n $python_exe ]]; then
    [[ $python_exe =~ ^[[:alpha:]]:\\ ]] || fail 'Indiquez un chemin absolu Windows pour Python.'
fi
if [[ -n $wheel ]]; then
    wheel=$(winpath "$wheel") || fail 'Le wheel doit se trouver sur un lecteur Windows local.'
fi

windows_dirs=$(pwsh.exe -NoProfile -NonInteractive -Command \
    '[Console]::OutputEncoding = [Text.UTF8Encoding]::new($false); [IO.Path]::GetTempPath(); [Environment]::GetFolderPath("LocalApplicationData")') ||
    fail 'PowerShell 7 ne démarre pas. Vérifiez l’interopérabilité WSL.'
mapfile -t dirs <<< "$windows_dirs"
(( ${#dirs[@]} == 2 )) || fail 'Dossiers Windows introuvables.'
windows_temp=${dirs[0]%$'\r'}
windows_local=${dirs[1]%$'\r'}
[[ $windows_temp =~ ^[[:alpha:]]:\\ && $windows_local =~ ^[[:alpha:]]:\\ ]] ||
    fail 'Les dossiers temporaires et privés Windows doivent se trouver sur un lecteur local.'
temp=$(wslpath -u "$windows_temp") || fail 'Dossier temporaire Windows inaccessible.'
local_appdata=$(wslpath -u "$windows_local") || fail 'Dossier privé Windows inaccessible.'

snapshot=$(mktemp -d -- "${temp%/}/pseudocraft-geometry.XXXXXXXX") ||
    fail 'Impossible de créer l’instantané Windows.'
output=
ready=0
cleanup() {
    rm -rf -- "$snapshot"
    if [[ -n $output && $ready == 0 ]]; then rm -rf -- "$output"; fi
}
trap cleanup EXIT

# Snapshot the committed source only. Never copy untracked documents from WSL.
printf 'Compilation du diagnostic Windows depuis %.12s (sans Tauri)…\n' "$head"
git -C "$root" archive "$head" | tar -xf - -C "$snapshot" ||
    fail 'Impossible de copier les sources commitées.'
if [[ $probe == m7_pdf_end_to_end ]]; then
    # Freeze identical measurement code for both production revisions. Do not
    # overlay any library, model pin, runtime code or private input.
    git show "$tool_head:crates/anonym-service/examples/m7_pdf_end_to_end.rs" > \
        "$snapshot/crates/anonym-service/examples/m7_pdf_end_to_end.rs"
    harness_digest=$(sha256sum -- "$snapshot/crates/anonym-service/examples/m7_pdf_end_to_end.rs")
    harness_digest=${harness_digest%% *}
fi
out_base="${local_appdata%/}/PseudoCraft/geometry-diagnostic"
mkdir -p -- "$out_base" || fail 'Impossible de créer le dossier privé Windows.'
output=$(mktemp -d -- "$out_base/build.XXXXXXXX") ||
    fail 'Impossible de créer le dossier de sortie.'

helper="$snapshot/.build-geometry-diagnostic.ps1"
cat > "$helper" <<'POWERSHELL'
param(
    [Parameter(Mandatory = $true)][string] $OutputDirectory,
    [string] $PythonExe,
    [string] $WheelPath,
    [ValidateSet('pdfium_geometry_diagnostic','m7_pdf_end_to_end')][string] $Probe
)
$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $false
[Console]::OutputEncoding = [Text.UTF8Encoding]::new($false)

function Invoke-Checked([string] $Label, [string] $Tool, [string[]] $Arguments) {
    Write-Host $Label
    & $Tool @Arguments
    if ($LASTEXITCODE -ne 0) { throw "$Label (code $LASTEXITCODE)." }
}
function Assert-LocalDirectory([string] $Path) {
    if ($Path -notmatch '^[a-z]:\\' -or
        [IO.DriveInfo]::new([IO.Path]::GetPathRoot($Path)).DriveType -notin @('Fixed', 'Removable', 'Ram')) {
        throw 'Ce build exige un volume Windows local.'
    }
    # Exclude redirection including in the output directory's ancestors.
    $item = Get-Item -LiteralPath $Path -Force
    while ($null -ne $item) {
        if ($item -isnot [IO.DirectoryInfo] -or ($item.Attributes -band [IO.FileAttributes]::ReparsePoint)) {
            throw 'Dossier Windows redirigé ou invalide.'
        }
        $item = $item.Parent
    }
}
if (!$IsWindows -or $PSVersionTable.PSVersion -lt [version]'7.4' -or
    [Runtime.InteropServices.RuntimeInformation]::OSArchitecture -ne 'X64' -or
    [Runtime.InteropServices.RuntimeInformation]::ProcessArchitecture -ne 'X64' -or
    [Environment]::OSVersion.Version.Build -lt 22000) {
    throw 'Windows 11 x64 et PowerShell 7.4+ x64 sont requis.'
}
$root = $PSScriptRoot
Assert-LocalDirectory $root
Assert-LocalDirectory $OutputDirectory
Set-Location -LiteralPath $root
$target = 'x86_64-pc-windows-msvc'
$env:RUSTUP_TOOLCHAIN = "1.95.0-$target"
foreach ($tool in 'rustup.exe', 'cargo.exe') {
    if (!(Get-Command $tool -CommandType Application -ErrorAction SilentlyContinue)) {
        throw "Outil Windows absent du PATH : $tool (Rustup requis)."
    }
}
$rust = & rustup.exe toolchain list
if ($LASTEXITCODE -ne 0 -or !($rust -match "^$($env:RUSTUP_TOOLCHAIN)(\s|$)")) {
    throw "Installez le toolchain Windows : rustup toolchain install $($env:RUSTUP_TOOLCHAIN) --profile minimal"
}
$buildTools = & (Join-Path $root 'scripts/select-windows-build-tools.ps1')

$pythonArgs = @()
if (!$PythonExe) {
    $launcher = Get-Command 'py.exe' -CommandType Application -ErrorAction SilentlyContinue
    if ($launcher) { $PythonExe = $launcher.Source; $pythonArgs = @('-3') }
    else {
        $python = Get-Command 'python.exe' -CommandType Application -ErrorAction SilentlyContinue
        if (!$python) { throw 'Python Windows absent ; préciser --python-exe.' }
        $PythonExe = $python.Source
    }
}
if ($PythonExe -notmatch '^[a-z]:\\' -or !(Test-Path -LiteralPath $PythonExe -PathType Leaf)) {
    throw 'Exécutable Python Windows invalide.'
}
Invoke-Checked 'Vérification de Python 3.11+' $PythonExe ($pythonArgs + @(
    '-c', 'import sys; sys.exit(0 if sys.version_info >= (3, 11) else 1)'
))

if (!$WheelPath) {
    $wheelName = 'pypdfium2-5.15.2-py3-none-win_amd64.whl'
    $WheelPath = Join-Path $root $wheelName
    $wheelUrl = 'https://files.pythonhosted.org/packages/fe/7f/8aa446529fa14523e5c18f89e823afc95526689f76a75efe68a82a10d850/'
    Invoke-WebRequest -Uri ($wheelUrl + $wheelName) -OutFile $WheelPath -TimeoutSec 120 -AllowInsecureRedirect:$false
}
$assets = Join-Path $OutputDirectory 'assets'
Invoke-Checked 'Préparation vérifiée de la DLL PDFium' $PythonExe ($pythonArgs + @(
    'research/pdf-compat/pdfium-worker/windows_asset.py', $WheelPath, $assets
))

Remove-Item Env:RUSTFLAGS, Env:CARGO_ENCODED_RUSTFLAGS, Env:CARGO_TARGET_X86_64_PC_WINDOWS_MSVC_RUSTFLAGS -ErrorAction SilentlyContinue
$workerTarget = Join-Path $root 'target/geometry-pdfium-worker'
try {
    $env:RUSTFLAGS = '-C target-feature=+crt-static'
    Invoke-Checked 'Compilation du worker PDFium confiné' 'cargo.exe' @(
        'build', '--locked', '--release', '--target', $target, '--target-dir', $workerTarget,
        '--manifest-path', 'crates/pdfium-worker/Cargo.toml', '--features', 'windows-confined'
    )
} finally { Remove-Item Env:RUSTFLAGS -ErrorAction SilentlyContinue }
$worker = Join-Path $assets 'pseudocraft-pdfium-worker.exe'
Copy-Item -LiteralPath (Join-Path $workerTarget "$target/release/pseudocraft-pdfium-worker.exe") -Destination $worker
$env:PSEUDOCRAFT_PDFIUM_WORKER_SHA256 = (Get-FileHash -LiteralPath $worker -Algorithm SHA256).Hash.ToLowerInvariant()

$features = if ($Probe -eq 'm7_pdf_end_to_end') { 'ocr-preview,native-test-support' } else { 'ocr-preview' }
$appTarget = Join-Path $root 'target/geometry-diagnostic'
Invoke-Checked "Compilation de l’exemple avec le worker épinglé" 'cargo.exe' @(
    'build', '--locked', '--release', '--target', $target, '--target-dir', $appTarget,
    '-p', 'anonym-service', '--features', $features, '--example', $Probe
)
Copy-Item -LiteralPath (Join-Path $appTarget "$target/release/examples/$Probe.exe") -Destination $OutputDirectory
POWERSHELL

helper_win=$(winpath "$helper") || fail 'Chemin de compilation Windows invalide.'
output_win=$(winpath "$output") || fail 'Chemin de sortie Windows invalide.'
args=(-OutputDirectory "$output_win" -Probe "$probe")
if [[ -n $python_exe ]]; then args+=(-PythonExe "$python_exe"); fi
if [[ -n $wheel ]]; then args+=(-WheelPath "$wheel"); fi
pwsh.exe -NoProfile -NonInteractive -File "$helper_win" "${args[@]}" ||
    fail 'La compilation Windows a échoué.'
binary_files=("$probe.exe" assets/pseudocraft-pdfium-worker.exe assets/pdfium.dll)
for file in "${binary_files[@]}"; do
    [[ -s "$output/$file" && ! -L "$output/$file" ]] || fail 'Build incomplet.'
done
(cd -- "$output" && sha256sum -- "${binary_files[@]}" > SHA256SUMS) ||
    fail 'Impossible de calculer les empreintes des fichiers compilés.'
printf '%s\n%s\n' "$head" "$tool_head" > "$output/REVISIONS"
if [[ $probe == m7_pdf_end_to_end ]]; then
    printf '%s\n%s\n' "$source_tree" "$harness_digest" >> "$output/REVISIONS"
fi
ready=1
printf '\nDossier à transmettre à --build-dir : %s\n' "$output"
