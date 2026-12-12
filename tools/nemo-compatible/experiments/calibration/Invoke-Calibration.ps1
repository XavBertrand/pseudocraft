param(
  [Parameter(Mandatory=$true)][string]$Txt,
  [Parameter(Mandatory=$true)][string]$Out,
  [string]$ModelDir,
  [string]$Ort,
  [string]$Captures,
  [string]$PrivateReference,
  [string]$PolicyDir,
  [string]$Python = 'python.exe'
)
$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest
if ((-not $Captures) -and ((-not $ModelDir) -or (-not $Ort))) {
  throw 'Indiquer les dossiers modèles et Runtime ORT, ou des captures DPAPI existantes.'
}
$root = (Resolve-Path (Join-Path $PSScriptRoot '../../../..')).Path
function Absolute([string]$p) { [IO.Path]::GetFullPath($p) }
$Txt = Absolute $Txt
$Out = Absolute $Out
if ((Test-Path -LiteralPath $Out) -or (-not (Test-Path -LiteralPath $Txt -PathType Leaf))) {
  throw 'Le TXT doit exister et le dossier de sortie ne doit pas déjà exister.'
}
$argsLocal = @('--txt',$Txt,'--out',$Out)
if ($Captures) { $argsLocal += @('--existing-captures',(Absolute $Captures)) }
else { $argsLocal += @('--model-dir',(Absolute $ModelDir),'--ort',(Absolute $Ort)) }
if ($PrivateReference) { $argsLocal += @('--private-reference',(Absolute $PrivateReference)) }
if ($PolicyDir) { $argsLocal += @('--policy-dir',(Absolute $PolicyDir)) }
$previousCommit = $env:PSEUDOCRAFT_EXPERIMENT_GIT
$previousTarget = $env:CARGO_TARGET_DIR
Push-Location $root
try {
  $sha = & git rev-parse HEAD
  if ($LASTEXITCODE -ne 0 -or $sha -cnotmatch '^[0-9a-f]{40}$') { throw 'Référence Git non vérifiable.' }
  $env:PSEUDOCRAFT_EXPERIMENT_GIT = $sha
  $env:CARGO_TARGET_DIR = Join-Path $root 'target/calibration-local'
  $target = 'x86_64-pc-windows-msvc'
  & cargo build --offline --locked --release --target $target -p anonym-service --features neural-replay --example nemo_capture_replay
  if ($LASTEXITCODE -ne 0) { throw 'Compilation hors ligne de la capture DPAPI échouée.' }
  & cargo build --offline --locked --release --target $target --manifest-path tools/nemo-compatible/rust/Cargo.toml --features experimental-capture --example calibration_preflight
  if ($LASTEXITCODE -ne 0) { throw 'Compilation hors ligne du prévol échouée.' }
  $exeRoot = Join-Path $env:CARGO_TARGET_DIR "$target/release/examples"
  $argsLocal += @('--capture-tool',(Join-Path $exeRoot 'nemo_capture_replay.exe'),
    '--preflight-tool',(Join-Path $exeRoot 'calibration_preflight.exe'),
    '--schemas',(Join-Path $root 'tools/nemo-compatible/experiments/schemas-s0-s1-s2.json'))
  & $Python (Join-Path $PSScriptRoot 'run_local.py') @argsLocal
  if ($LASTEXITCODE -ne 0) { throw 'Rejeu local incomplet ; aucune conclusion de pseudonymisation ne peut être tirée.' }
} finally {
  $env:PSEUDOCRAFT_EXPERIMENT_GIT = $previousCommit
  $env:CARGO_TARGET_DIR = $previousTarget
  Pop-Location
}
