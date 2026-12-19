param(
    [Parameter(Mandatory)][string]$Application,
    [Parameter(Mandatory)][string]$Evidence
)
Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'
if (!$IsWindows -or $env:GITHUB_ACTIONS -ne 'true' -or
    $env:RUNNER_ENVIRONMENT -ne 'github-hosted' -or !$env:RUNNER_TEMP) {
    throw 'Requires ephemeral GitHub-hosted Windows with native WebView2.'
}
$root = (Get-Item (Join-Path $PSScriptRoot '../..')).FullName
$app = (Get-Item -LiteralPath $Application).FullName
$reportedPath = [System.IO.Path]::GetFullPath($Evidence)
if (Test-Path -LiteralPath $reportedPath) { throw 'Evidence location already exists' }
New-Item -ItemType Directory -Path $reportedPath | Out-Null
$work = Join-Path $env:RUNNER_TEMP ('pseudocraft-identity-ux-' + [Guid]::NewGuid().ToString('N'))
New-Item -ItemType Directory -Path $work | Out-Null
try {
    $wv = @(Get-ChildItem -LiteralPath "${env:ProgramFiles(x86)}/Microsoft/EdgeWebView/Application" -Filter msedgewebview2.exe -Recurse -File |
        Where-Object { $_.Directory.Name -match '^\d+\.\d+\.\d+\.\d+$' } |
        Sort-Object { [Version]$_.Directory.Name } -Descending)
    if (!$wv.Count) { throw 'Installed Evergreen WebView2 was not found' }
    $version = $wv[0].Directory.Name
    $zip = Join-Path $work 'edgedriver.zip'
    Invoke-WebRequest -Uri "https://msedgedriver.microsoft.com/$version/edgedriver_win64.zip" -OutFile $zip -TimeoutSec 60
    $edge = Join-Path $work 'edge'
    Expand-Archive -LiteralPath $zip -DestinationPath $edge
    $driver = Join-Path $edge 'msedgedriver.exe'
    $signature = Get-AuthenticodeSignature -LiteralPath $driver
    if ($signature.Status -ne 'Valid' -or $signature.SignerCertificate.Subject -notmatch '(^|, )O=Microsoft Corporation(,|$)') {
        throw 'Microsoft EdgeDriver Authenticode verification failed'
    }
    $versionLine = & $driver --version
    if ($LASTEXITCODE -ne 0 -or $versionLine -notmatch [Regex]::Escape($version)) {
        throw 'EdgeDriver version does not match system WebView2'
    }
    $manifest = [ordered]@{
        schema = 1
        windows = [Environment]::OSVersion.Version.ToString()
        webview2 = $version
        driver_version = $versionLine
        driver_sha256 = (Get-FileHash -LiteralPath $driver).Hash.ToLowerInvariant()
        application_sha256 = (Get-FileHash -LiteralPath $app).Hash.ToLowerInvariant()
        commit = $env:GITHUB_SHA
        initial_state = 'unmeasured'
        expected_scope = 'native_unresolved_preview_only'
        synthetic_only = $true
    }
    $manifest | ConvertTo-Json | Set-Content -LiteralPath (Join-Path $reportedPath 'runtime.json') -Encoding utf8NoBOM
    $cache = Join-Path $env:USERPROFILE '.pseudocraft/models'
    if (Test-Path -LiteralPath $cache) {
        $graphs = @(Get-ChildItem -LiteralPath $cache -Recurse -File |
            Where-Object { $_.Extension -in '.onnx','.ort','.gguf','.safetensors','.bin' })
        if ($graphs.Count) { throw 'Synthetic smoke refuses pre-existing model graphs' }
    }
    $settings = Join-Path $cache 'settings'
    New-Item -ItemType Directory -Force -Path $settings | Out-Null
    [ordered]@{contextual_enabled=$false; augmentation_enabled=$false; automatic_downloads=$false} |
        ConvertTo-Json | Set-Content -LiteralPath (Join-Path $settings 'models.json') -Encoding utf8NoBOM
    py -3 -B (Join-Path $PSScriptRoot 'run-preview.py') --application $app --driver $driver --work $work --evidence $reportedPath --root $root
    if ($LASTEXITCODE -ne 0) { throw 'Independent native preview scenario failed' }
    $r=Get-Content -LiteralPath (Join-Path $reportedPath 'native-preview.json') -Raw | ConvertFrom-Json
    if ($r.scope -ne 'native_unresolved_preview_only' -or $r.publication_attempted) { throw 'Invalid preview evidence' }
    if ($r.outcome.state -eq 'preview') {
        $preview=Join-Path $work 'preview-private.txt'
        $source=Join-Path $env:RUNNER_TEMP 'pc57-grouped-fixture/texts/UI-1.txt'
        $key=Join-Path $env:RUNNER_TEMP 'pc57-grouped-fixture-evaluator/truth.json'
        $score=Join-Path $reportedPath 'external-preview-score.json'
        py -3 -B (Join-Path $PSScriptRoot 'preview_score.py') $source $preview $key $score
        if ($LASTEXITCODE -ne 0) { throw 'Independent offline preview check could not run' }
        $receipt=Get-Content -LiteralPath $score -Raw | ConvertFrom-Json
        if ($receipt.preview_sha256 -ne $r.outcome.preview_sha256 -or $receipt.source_sha256 -ne $r.input_sha256) {
            throw 'Scored bytes differ from browser observation'
        }
        if (!$receipt.exact_literal_and_anchor_diagnostic_pass) { throw 'Provisional preview literal/anchor diagnostic failed' }
    }
} finally {
    Remove-Item -ErrorAction SilentlyContinue -Recurse -Force -LiteralPath $work
}
