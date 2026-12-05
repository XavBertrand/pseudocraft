param(
    [Parameter(Mandatory = $true)][string] $Executable,
    [Parameter(Mandatory = $true)][string] $RuntimeDirectory,
    [Parameter(Mandatory = $true)][string] $Destination,
    [string] $CrtDirectory,
    [string] $PdfiumDirectory,
    [Parameter(Mandatory = $true)][string] $NoticeDirectory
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
    foreach ($name in 'DeBERTa-MIT.txt', 'GLiNER-Apache-2.0.txt', 'MODEL-NOTICE.txt', 'Microsoft-CRT.txt') {
        Copy-Verified (Join-Path $PSScriptRoot "licenses/$name") "licenses/$name"
    }
    $noticeRoot = (Get-Item -LiteralPath $NoticeDirectory).FullName
    foreach ($required in 'index.json', 'WINDOWS-REDISTRIBUTION.md', 'windows-redistribution.json', 'sources/option-ext-0.2.0.crate', 'sources/SOURCES.txt') {
        if (!(Test-Path -LiteralPath (Join-Path $noticeRoot $required) -PathType Leaf)) {
            throw "Missing distribution notice: $required"
        }
    }
    foreach ($record in (Get-ChildItem -LiteralPath $noticeRoot -File -Recurse)) {
        $relative = [IO.Path]::GetRelativePath($noticeRoot, $record.FullName).Replace([char]92, [char]47)
        $leaf = "licenses/distribution/$relative"
        New-Item -ItemType Directory -Force -Path (Split-Path -Parent (Join-Path $stage $leaf)) | Out-Null
        Copy-Verified $record.FullName $leaf
    }
    if ($PdfiumDirectory) {
        $pin = $env:PSEUDOCRAFT_PDFIUM_WORKER_SHA256
        if ($pin -cnotmatch '^[0-9a-f]{64}$') { throw 'Expected a baked-in PDFium worker checksum.' }
        $worker = Join-Path $PdfiumDirectory 'pseudocraft-pdfium-worker.exe'
        $pdfium = Join-Path $PdfiumDirectory 'pdfium.dll'
        if (!(Test-X64Pe $worker) -or !(Test-X64Pe $pdfium)) { throw 'Expected Windows x64 PDFium assets.' }
        Copy-Verified $worker 'assets/pseudocraft-pdfium-worker.exe' $pin
        Copy-Verified $pdfium 'assets/pdfium.dll' '42d87f68957d745ce9377dfb1d8d63691e19082a7ec29ff421d22779d3142b29'
        $noticeDir = Join-Path $PdfiumDirectory 'licenses'
        foreach ($notice in (Get-ChildItem -LiteralPath $noticeDir -File -Recurse)) {
            $relative = [IO.Path]::GetRelativePath($noticeDir, $notice.FullName).Replace([char]92, [char]47)
            $leaf = "licenses/pdfium/$relative"
            New-Item -ItemType Directory -Force -Path (Split-Path -Parent (Join-Path $stage $leaf)) | Out-Null
            Copy-Verified $notice.FullName $leaf
        }
        if (!$inventory.Contains('licenses/pdfium/BUILD_LICENSES/pdfium.txt')) { throw 'Missing PDFium notices.' }
    }
    Copy-Verified $exe.FullName 'PseudoCraft-TXT-EXPERIMENTAL.exe'
    Copy-Verified (Join-Path $PSScriptRoot '../../docs/milestones/M3B-tasks.md') 'M3B-tasks.md'
    Copy-Verified (Join-Path $PSScriptRoot '../../docs/milestones/C01-tasks.md') 'C01-tasks.md'
    foreach ($path in @('PseudoCraft-TXT-EXPERIMENTAL.exe',
                         'assets/onnxruntime.dll', 'assets/onnxruntime_providers_shared.dll',
                         'assets/LICENSE', 'assets/ThirdPartyNotices.txt')) {
        if (!$inventory.Contains($path)) { throw "Incomplete runtime layout: $path" }
    }
    $inventory.GetEnumerator() | ForEach-Object { "$($_.Value)  $($_.Key)" } |
        Set-Content -LiteralPath (Join-Path $stage 'SHA256SUMS') -Encoding Ascii
    [System.IO.Directory]::Move($stage, $dest)
    Write-Output "Verified Windows runtime package: $dest"
} finally {
    if (Test-Path -LiteralPath $stage) { Remove-Item -LiteralPath $stage -Recurse -Force }
}
