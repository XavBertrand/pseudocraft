param([Parameter(Mandatory)][string]$Application)
Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'
if (!$IsWindows -or $env:GITHUB_ACTIONS -ne 'true' -or
    $env:RUNNER_ENVIRONMENT -ne 'github-hosted' -or !$env:RUNNER_TEMP) {
    throw 'This bootstrap is intentionally restricted to an ephemeral Windows GitHub-hosted runner.'
}
$root = (Get-Item (Join-Path $PSScriptRoot '../..')).FullName
$app = (Get-Item -LiteralPath $Application).FullName
$work = Join-Path $env:RUNNER_TEMP ('pseudocraft-webview-' + [Guid]::NewGuid().ToString('N'))
New-Item -ItemType Directory -Path $work | Out-Null
try {
    # Query the machine WebView2 runtime itself, not the Edge browser version.
    $wv = @(Get-ChildItem -LiteralPath "${env:ProgramFiles(x86)}/Microsoft/EdgeWebView/Application" -Filter msedgewebview2.exe -Recurse -File |
        Where-Object { $_.Directory.Name -match '^\d+\.\d+\.\d+\.\d+$' } |
        Sort-Object { [Version]$_.Directory.Name } -Descending)
    if (!$wv.Count) { throw 'Installed Evergreen WebView2 was not found.' }
    $version = $wv[0].Directory.Name
    Write-Host "Evergreen WebView2: $version; actual staged executable: SHA-256 $((Get-FileHash $app).Hash)"
    $zip = Join-Path $work 'edgedriver.zip'
    Invoke-WebRequest -Uri "https://msedgedriver.microsoft.com/$version/edgedriver_win64.zip" -OutFile $zip -TimeoutSec 60
    $edge = Join-Path $work 'edge'
    Expand-Archive -LiteralPath $zip -DestinationPath $edge
    $driver = Join-Path $edge 'msedgedriver.exe'
    $signature = Get-AuthenticodeSignature -LiteralPath $driver
    if ($signature.Status -ne 'Valid' -or $signature.SignerCertificate.Subject -notmatch '(^|, )O=Microsoft Corporation(,|$)') {
        throw 'Microsoft EdgeDriver Authenticode verification failed.'
    }
    $driverVersion = & $driver --version
    if ($LASTEXITCODE -ne 0 -or $driverVersion -notmatch [Regex]::Escape($version)) {
        throw 'EdgeDriver version does not match system WebView2.'
    }

    $download = Join-Path $work 'pins'
    py -3 (Join-Path $root 'tools/m3b/prepare-offline-models.py') $download gliner ocr orientation | Out-Null
    if ($LASTEXITCODE -ne 0) { throw 'Official pinned synthetic-qualification models failed to download.' }
    $pin = Get-Content -Raw (Join-Path $root 'tools/m3b/model-release.json') | ConvertFrom-Json
    if ($pin.file -notmatch '^[A-Za-z0-9._-]+\.zip$') { throw 'Wrong GLiNER archive name.' }
    $cache = Join-Path ([Environment]::GetFolderPath('UserProfile')) '.pseudocraft/models'
    $cacheGliner = Join-Path $cache 'gliner'
    $cacheOcr = Join-Path $cache 'ocr'
    New-Item -ItemType Directory -Force -Path $cacheGliner,$cacheOcr | Out-Null
    Expand-Archive -Force -LiteralPath (Join-Path $download ('gliner/' + $pin.file)) -DestinationPath $cacheGliner
    foreach ($asset in (Get-Content -Raw (Join-Path $root 'tools/m3b/ocr-model-release.json') | ConvertFrom-Json).assets) {
        if ($asset.pack -notin 'ocr', 'orientation') { continue }
        if ($asset.file -notmatch '^[A-Za-z0-9._-]+\.onnx$') { throw 'Wrong OCR asset name.' }
        Copy-Item -LiteralPath (Join-Path $download ($asset.pack + '/' + $asset.file)) -Destination $cacheOcr -Force
    }
    # Application loaders independently check the staged immutable assets.
    $fixture = Join-Path $root 'crates/anonym-service/tests/fixtures/ocr-review/printed.pdf'
    py -3 (Join-Path $PSScriptRoot 'run.py') --application $app --driver $driver --work $work --fixture $fixture
    $durableSmoke = $LASTEXITCODE
    $directStudy = @()
    foreach ($trial in 1..3) {
        Write-Host "Direct grouping native qualification trial $trial/3"
        $studyWork = Join-Path $work "identity-study-$trial"
        New-Item -ItemType Directory -Path $studyWork | Out-Null
        $env:PSEUDOCRAFT_SYNTHETIC_TRIAL = "$trial"
        py -3 (Join-Path $PSScriptRoot 'run.py') --application $app --driver $driver --work $studyWork --fixture $fixture --identity-study direct
        $directStudy += $LASTEXITCODE
    }
    if ($durableSmoke -ne 0 -or @($directStudy | Where-Object { $_ -ne 0 }).Count -ne 0) {
        throw "Real Windows WebView2 qualification did not pass (durable smoke: $durableSmoke, direct identities: $directStudy)."
    }
} finally {
    Remove-Item -Recurse -Force -LiteralPath $work
}
