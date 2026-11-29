param(
    [Parameter(Mandatory = $true)][string] $Executable,
    [Parameter(Mandatory = $true)][string] $ModelDirectory,
    [Parameter(Mandatory = $true)][string] $RuntimeDirectory,
    [Parameter(Mandatory = $true)][string] $Destination
)
$ErrorActionPreference = 'Stop'
$exe = Get-Item -LiteralPath $Executable
if ($exe.VersionInfo.ProductName -notlike 'PseudoCraft TXT*') {
    throw "Choisissez l’exécutable PseudoCraft TXT expérimental."
}
$modelManifest = Get-Content (Join-Path $PSScriptRoot '../m2/measured-graph.json') -Raw | ConvertFrom-Json
$runtimeManifest = (Get-Content (Join-Path $PSScriptRoot '../m2/runtime-assets.json') -Raw | ConvertFrom-Json).windows
$dest = $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($Destination)
if (Test-Path -LiteralPath $dest) { throw 'Le dossier de destination doit être nouveau.' }
$parent = Split-Path -Parent $dest
$stage = Join-Path $parent ('.pseudocraft-' + [Guid]::NewGuid().ToString('N'))
$assets = Join-Path $stage 'assets'

function Copy-Verified([string] $Source, [string] $Hash, [long] $Bytes = -1) {
    $file = Get-Item -LiteralPath $Source
    if ($file.PSIsContainer -or ($Bytes -ge 0 -and $file.Length -ne $Bytes)) {
        throw 'Taille de ressource incorrecte.'
    }
    $target = Join-Path $assets $file.Name
    Copy-Item -LiteralPath $file.FullName -Destination $target
    if ((Get-FileHash -LiteralPath $target -Algorithm SHA256).Hash.ToLowerInvariant() -ne $Hash) {
        throw "Ressource non conforme : $($file.Name)"
    }
}

try {
    New-Item -ItemType Directory -Path $assets | Out-Null
    foreach ($entry in $modelManifest.PSObject.Properties) {
        Copy-Verified -Source (Join-Path $ModelDirectory $entry.Name) -Hash $entry.Value.sha256 -Bytes $entry.Value.bytes
    }
    foreach ($entry in $runtimeManifest.files.PSObject.Properties) {
        $leaf = Split-Path -Leaf $entry.Name
        Copy-Verified -Source (Join-Path $RuntimeDirectory $leaf) -Hash $entry.Value
    }
    Copy-Item -LiteralPath $exe.FullName -Destination (Join-Path $stage 'PseudoCraft-TXT-EXPERIMENTAL.exe')
    [System.IO.Directory]::Move($stage, $dest)
    Write-Output 'Le dossier PseudoCraft TXT expérimental est prêt.'
} finally {
    if (Test-Path -LiteralPath $stage) { Remove-Item -LiteralPath $stage -Recurse -Force }
}
