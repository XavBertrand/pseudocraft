param(
    [Parameter(Mandatory = $true)][string] $Executable,
    [Parameter(Mandatory = $true)][string] $ModelDirectory,
    [Parameter(Mandatory = $true)][string] $RuntimeDirectory,
    [Parameter(Mandatory = $true)][string] $Destination,
    [string] $CrtDirectory
)
$ErrorActionPreference = 'Stop'
$exe = Get-Item -LiteralPath $Executable
if ($exe.VersionInfo.ProductName -notlike 'PseudoCraft TXT*') {
    throw 'Expected the experimental PseudoCraft executable.'
}
$m2 = Join-Path $PSScriptRoot '../m2'
$runtimeManifest = (Get-Content (Join-Path $m2 'runtime-assets.json') -Raw | ConvertFrom-Json).windows
if (!$CrtDirectory) {
    $vswhere = Join-Path ${env:ProgramFiles(x86)} 'Microsoft Visual Studio/Installer/vswhere.exe'
    $vs = & $vswhere -latest -products '*' -version '[17.0,18.0)' -property installationPath
    if (!$vs) { throw 'Visual Studio 2022 x64 redistributable components are required for packaging.' }
    $CrtDirectory = Get-ChildItem -LiteralPath (Join-Path $vs 'VC/Redist/MSVC') -Directory |
        Where-Object Name -Match '^\d+(\.\d+)+$' |
        Sort-Object { [version]$_.Name } -Descending |
        ForEach-Object { Join-Path $_.FullName 'x64/Microsoft.VC143.CRT' } |
        Where-Object { Test-Path -LiteralPath $_ -PathType Container } |
        Select-Object -First 1
    if (!$CrtDirectory) { throw 'Visual Studio 2022 x64 app-local CRT directory is missing.' }
}
$dest = $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($Destination)
if (Test-Path -LiteralPath $dest) { throw 'The destination must be new.' }
$stage = Join-Path (Split-Path -Parent $dest) ('.pseudocraft-' + [Guid]::NewGuid().ToString('N'))
$inventory = [ordered]@{}

function Copy-Verified([string] $Source, [string] $RelativePath, [string] $Hash) {
    $file = Get-Item -LiteralPath $Source
    if ($file.PSIsContainer) { throw "Expected a file: $RelativePath" }
    if (!$Hash) { $Hash = (Get-FileHash -LiteralPath $file.FullName -Algorithm SHA256).Hash.ToLowerInvariant() }
    $target = Join-Path $stage $RelativePath
    Copy-Item -LiteralPath $file.FullName -Destination $target
    if ((Get-FileHash -LiteralPath $target -Algorithm SHA256).Hash.ToLowerInvariant() -ne $Hash) {
        throw "SHA256 mismatch: $RelativePath"
    }
    $inventory.Add($RelativePath, $Hash)
}

function Test-X64Pe([string] $Path) {
    $reader = [IO.BinaryReader]::new([IO.File]::OpenRead($Path))
    try {
        [void]$reader.BaseStream.Seek(60, [IO.SeekOrigin]::Begin)
        $peOffset = $reader.ReadUInt32()
        [void]$reader.BaseStream.Seek($peOffset, [IO.SeekOrigin]::Begin)
        return $reader.ReadUInt32() -eq 0x4550 -and $reader.ReadUInt16() -eq 0x8664
    } finally {
        $reader.Dispose()
    }
}

try {
    New-Item -ItemType Directory -Path (Join-Path $stage 'assets'), (Join-Path $stage 'licenses') | Out-Null
    $modelHashes = @{}
    foreach ($line in Get-Content -LiteralPath (Join-Path $m2 'local-model.sha256')) {
        $hash, $name = $line -split '\s+', 2
        $modelHashes.Add($name.Trim(), $hash)
    }
    foreach ($name in 'model.onnx', 'tokenizer.json', 'gliner_config.json', 'tokenizer_config.json', 'integrity.json') {
        if (!$modelHashes.ContainsKey($name)) { throw "Missing model hash: $name" }
        Copy-Verified (Join-Path $ModelDirectory $name) "assets/$name" $modelHashes[$name]
    }
    foreach ($entry in $runtimeManifest.files.PSObject.Properties) {
        $leaf = Split-Path -Leaf $entry.Name
        Copy-Verified (Join-Path $RuntimeDirectory $leaf) "assets/$leaf" $entry.Value
    }
    foreach ($name in 'msvcp140.dll', 'msvcp140_1.dll', 'vcruntime140.dll', 'vcruntime140_1.dll') {
        $source = Join-Path $CrtDirectory $name
        $signature = Get-AuthenticodeSignature -LiteralPath $source
        if (!(Test-X64Pe $source) -or $signature.Status -ne 'Valid' -or $signature.SignerCertificate.Subject -notmatch '(?:^|,\s*)(?:O|CN)=Microsoft Corporation(?:,|$)') {
            throw "Expected a Microsoft-signed x64 redistributable: $name"
        }
        Copy-Verified $source $name
    }
    foreach ($name in 'local-model.sha256', 'measured-graph.json', 'source-assets.json', 'runtime-assets.json') {
        Copy-Verified (Join-Path $m2 $name) "assets/$name"
    }
    Copy-Verified (Join-Path $PSScriptRoot 'model-release.json') 'assets/model-release.json'
    foreach ($name in 'DeBERTa-MIT.txt', 'GLiNER-Apache-2.0.txt', 'MODEL-NOTICE.txt', 'Microsoft-CRT.txt') {
        Copy-Verified (Join-Path $PSScriptRoot "licenses/$name") "licenses/$name"
    }
    Copy-Verified $exe.FullName 'PseudoCraft-TXT-EXPERIMENTAL.exe'
    Copy-Verified (Join-Path $PSScriptRoot '../../docs/milestones/M3B-tasks.md') 'M3B-tasks.md'
    foreach ($path in @('PseudoCraft-TXT-EXPERIMENTAL.exe', 'assets/model.onnx', 'assets/tokenizer.json',
                         'assets/onnxruntime.dll', 'assets/onnxruntime_providers_shared.dll',
                         'assets/LICENSE', 'assets/ThirdPartyNotices.txt')) {
        if (!$inventory.Contains($path)) { throw "Incomplete runtime layout: $path" }
    }
    $inventory.GetEnumerator() | ForEach-Object { "$($_.Value)  $($_.Key)" } |
        Set-Content -LiteralPath (Join-Path $stage 'SHA256SUMS') -Encoding Ascii
    [System.IO.Directory]::Move($stage, $dest)
    Write-Output "Verified standalone package: $dest"
} finally {
    if (Test-Path -LiteralPath $stage) { Remove-Item -LiteralPath $stage -Recurse -Force }
}
