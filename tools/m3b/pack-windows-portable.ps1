param(
    [Parameter(Mandatory = $true)][string] $Stage,
    [Parameter(Mandatory = $true)][string] $Portable,
    [string] $Readme = (Join-Path $PSScriptRoot '../../docs/windows-light-validation.md')
)
$ErrorActionPreference = 'Stop'
$layout = Join-Path ([IO.Path]::GetTempPath()) "pseudocraft-portable-$([guid]::NewGuid().ToString('N'))"
$app = Join-Path $layout '_application'
try {
    New-Item -ItemType Directory -Path $app -Force | Out-Null
    # Keep the application and its verified assets beside one another.
    Copy-Item -LiteralPath (Join-Path $Stage 'PseudoCraft-Prerequisites.exe') -Destination (Join-Path $layout 'PseudoCraft.exe')
    foreach ($entry in Get-ChildItem -LiteralPath $Stage) {
        Copy-Item -LiteralPath $entry.FullName -Recurse -Destination $app
    }
    Copy-Item -LiteralPath $Readme -Destination (Join-Path $layout 'LISEZ-MOI-READ-ME.md')
    Compress-Archive -Path (Join-Path $layout '*') -DestinationPath $Portable
} finally {
    if (Test-Path -LiteralPath $layout) { Remove-Item -LiteralPath $layout -Recurse -Force }
}
