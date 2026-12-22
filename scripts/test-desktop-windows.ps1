param(
    [ValidatePattern('^[a-z0-9,-]+$')] [string] $Features = 'lexical-temporal-hybrid',
    [string] $Filter,
    [ValidatePattern('^[a-z][a-z0-9-]*$')] [string] $Package = 'anonymapp',
    # Runs only the ignored tests matching the filter, showing their output.
    [switch] $Ignored
)
$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $false
if (!$IsWindows) { throw 'Ce script compile et teste le crate desktop sous Windows.' }
$root = Split-Path -Parent $PSScriptRoot
Set-Location -LiteralPath $root

# Same toolchain preparation as scripts/test-nemo-s2-native.ps1.
$target = 'x86_64-pc-windows-msvc'
$env:RUSTUP_TOOLCHAIN = "1.95.0-$target"
$env:LIBCLANG_PATH = 'C:\Program Files\LLVM\bin'
$vc = & ./scripts/select-windows-build-tools.ps1
$env:CMAKE_GENERATOR = 'Ninja'
$env:CMAKE_C_COMPILER = $vc.Compiler.Replace('\', '/')
$env:CMAKE_CXX_COMPILER = $env:CMAKE_C_COMPILER
$env:CMAKE_LINKER = $vc.Linker.Replace('\', '/')
$env:CARGO_TARGET_X86_64_PC_WINDOWS_MSVC_LINKER = $vc.Linker
$env:CARGO_TARGET_DIR = Join-Path $root 'target'

# Tauri embeds the frontend directory at compile time. Tests never display it,
# so the temporary snapshot only needs a placeholder, without any npm install.
$dist = Join-Path $root 'apps/desktop/dist'
if (!(Test-Path -LiteralPath (Join-Path $dist 'index.html') -PathType Leaf)) {
    New-Item -ItemType Directory -Force -Path $dist | Out-Null
    Set-Content -LiteralPath (Join-Path $dist 'index.html') -Value '<!doctype html><title>test</title>'
}

$arguments = @('test', '--locked', '-p', $Package, '--features', $Features, '--target', $target)
if ($Filter) { $arguments += $Filter }
if ($Ignored) { $arguments += @('--', '--ignored', '--nocapture') }
$log = [Collections.Generic.List[string]]::new()
& cargo @arguments 2>&1 | ForEach-Object {
    Write-Host "$_"
    $log.Add("$_")
}
$code = $LASTEXITCODE

Write-Host "`n=== Résumé (features : $Features) ==="
$summary = @($log | Where-Object { $_ -match '^(test result:|test .+ \.\.\. FAILED|error(\[\w+\])?:)' })
if ($summary.Count) { $summary | ForEach-Object { Write-Host $_ } }
else { Write-Host 'Aucun résultat de test : la compilation a échoué avant leur exécution.' }
Write-Host "Code de sortie de cargo : $code"
exit $code
