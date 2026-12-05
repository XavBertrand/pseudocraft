param(
    [Parameter(Mandatory = $true)][string] $Stage,
    [Parameter(Mandatory = $true)][string] $Portable,
    [Parameter(Mandatory = $true)][string] $Setup,
    [Parameter(Mandatory = $true)][string] $Evidence
)
$ErrorActionPreference = 'Stop'
$root = Join-Path ([IO.Path]::GetTempPath()) "pseudocraft-notice-audit-$([Guid]::NewGuid().ToString('N'))"
$sevenZip = Join-Path $env:ProgramFiles '7-Zip/7z.exe'
if (!(Test-Path -LiteralPath $sevenZip -PathType Leaf)) { throw '7-Zip is required to inspect NSIS without executing it.' }

function License-Hashes([string] $Dir) {
    $base = (Get-Item -LiteralPath $Dir).FullName
    $map = @{}
    foreach ($file in (Get-ChildItem -LiteralPath (Join-Path $base 'licenses') -Recurse -File)) {
        $relative = [IO.Path]::GetRelativePath($base, $file.FullName).Replace([char]92, [char]47)
        $map.Add($relative, (Get-FileHash -LiteralPath $file.FullName -Algorithm SHA256).Hash)
    }
    foreach ($name in 'assets/LICENSE', 'assets/ThirdPartyNotices.txt') {
        $map.Add($name, (Get-FileHash -LiteralPath (Join-Path $base $name) -Algorithm SHA256).Hash)
    }
    return $map
}

try {
    $zipOut = Join-Path $root 'portable'
    $nsisOut = Join-Path $root 'setup'
    New-Item -ItemType Directory -Path $root | Out-Null
    Expand-Archive -LiteralPath $Portable -DestinationPath $zipOut
    & $sevenZip x '-tNsis' "-o$nsisOut" -y $Setup | Out-Null
    if ($LASTEXITCODE -ne 0) { throw 'Unable to inspect NSIS payload.' }
    $expected = License-Hashes $Stage
    $portableHashes = License-Hashes $zipOut
    $setupHashes = License-Hashes $nsisOut
    foreach ($actual in $portableHashes, $setupHashes) {
        if ($actual.Count -ne $expected.Count) { throw 'Packaged notice count differs from staging.' }
        foreach ($name in $expected.Keys) {
            if ($actual[$name] -ne $expected[$name]) { throw "Packaged notice missing or different: $name" }
        }
    }
    foreach ($pattern in 'licenses/distribution/rust/hayro-interpret-*/assets/LICENSE_FOXIT',
                         'licenses/distribution/rust/hayro-cmap-*/assets/LICENSE.txt',
                         'licenses/distribution/rust/option-ext-0.2.0/*LICENSE*',
                         'licenses/distribution/sources/option-ext-0.2.0.crate',
                         'licenses/distribution/sources/SOURCES.txt',
                         'licenses/distribution/HAYRO-ASSET-ATTRIBUTION.txt',
                         'licenses/distribution/WINDOWS-NATIVE-SOURCES.md',
                         'licenses/distribution/native/nsis-3.10/upstream/COPYING',
                         'licenses/distribution/native/nsis-tauri-utils-0.6.1/upstream/LICENSE_MIT',
                         'licenses/distribution/WINDOWS-REDISTRIBUTION.md',
                         'licenses/distribution/index.json') {
        if (!($expected.Keys | Where-Object { $_ -like $pattern })) { throw "Notice not staged: $pattern" }
    }
    $webview = @(Get-ChildItem -LiteralPath $nsisOut -Recurse -File -Filter 'MicrosoftEdgeWebView2RuntimeInstaller.exe')
    if ($webview.Count -ne 1) { throw 'Expected one nested Evergreen installer.' }
    $signature = Get-AuthenticodeSignature -LiteralPath $webview[0].FullName
    $index = Get-Content -LiteralPath (Join-Path $Stage 'licenses/distribution/index.json') -Raw | ConvertFrom-Json
    $policy = Get-Content -LiteralPath (Join-Path $Stage 'licenses/distribution/windows-redistribution.json') -Raw | ConvertFrom-Json
    $sha = [ordered]@{}
    foreach ($name in ($expected.Keys | Sort-Object)) { $sha[$name] = $expected[$name].ToLowerInvariant() }
    $result = [ordered]@{
        source_commit = $env:GITHUB_SHA
        portable_sha256 = (Get-FileHash -LiteralPath $Portable -Algorithm SHA256).Hash.ToLowerInvariant()
        setup_sha256 = (Get-FileHash -LiteralPath $Setup -Algorithm SHA256).Hash.ToLowerInvariant()
        notice_files_in_each = $expected.Count
        identical_to_staging = $true
        files = $sha
        dependency_records = $index.packages.Count
        without_notice_file = $index.without_notice_file
        webview_installer_sha256 = (Get-FileHash -LiteralPath $webview[0].FullName -Algorithm SHA256).Hash.ToLowerInvariant()
        webview_installer_file_version = $webview[0].VersionInfo.FileVersion
        webview_installer_signature = [string]$signature.Status
        webview_installer_signer = $signature.SignerCertificate.Subject
        redistribution = $policy.status
        blockers = $policy.blockers
    }
    $result | ConvertTo-Json -Depth 8 | Set-Content -LiteralPath $Evidence -Encoding utf8
    Write-Output "Verified $($expected.Count) identical notices in both generated Windows payloads."
    Write-Output "Windows public binary redistribution: $($policy.status)"
    if ($env:GITHUB_OUTPUT) {
        $publish = ($policy.status -ceq 'approved' -and @($policy.blockers).Count -eq 0 `
            -and @($index.without_notice_file).Count -eq 0 -and $signature.Status -eq 'Valid' `
            -and $signature.SignerCertificate.Subject -match '(?:^|,\s*)(?:O|CN)=Microsoft Corporation(?:,|$)')
        "publish=$($publish.ToString().ToLowerInvariant())" | Add-Content -LiteralPath $env:GITHUB_OUTPUT -Encoding utf8
    }
} finally {
    if (Test-Path -LiteralPath $root) { Remove-Item -LiteralPath $root -Recurse -Force }
}
