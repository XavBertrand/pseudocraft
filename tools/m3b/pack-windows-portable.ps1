param(
    [Parameter(Mandatory = $true)][string] $Stage,
    [Parameter(Mandatory = $true)][string] $Portable,
    [string] $ReadMe = (Join-Path $PSScriptRoot '../../docs/windows-light-validation.md'),
    [string] $ReadMeName = 'LISEZ-MOI-READ-ME.md',
    # A release names the commit it was built from.
    [string] $Commit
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
    Copy-Item -LiteralPath $ReadMe -Destination (Join-Path $layout $ReadMeName)
    if ($Commit) { Set-Content -LiteralPath (Join-Path $layout 'VERSION.txt') -Value $Commit -Encoding Ascii }
    Compress-Archive -Path (Join-Path $layout '*') -DestinationPath $Portable
} finally {
    if (Test-Path -LiteralPath $layout) { Remove-Item -LiteralPath $layout -Recurse -Force }
}
