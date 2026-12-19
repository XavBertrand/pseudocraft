param(
    [Parameter(Mandatory)][string]$Application,
    [Parameter(Mandatory)][string]$Evidence,
    [switch]$Smoke,
    [switch]$InitialDecision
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
        expected_modes = @('U0', 'U1', 'U2')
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
    $flags = @()
    if ($Smoke -and $InitialDecision) { throw 'Choose one native trial scope' }
    if ($Smoke) { $flags += '--smoke' }
    if ($InitialDecision) { $flags += '--initial-decision' }
    py -3 -B (Join-Path $PSScriptRoot 'run-u012.py') --application $app --driver $driver --work $work --evidence $reportedPath --root $root @flags
    if ($LASTEXITCODE -ne 0) { throw 'Dedicated native U0/U1/U2 qualification failed' }
    if ($InitialDecision) {
        $decision = Get-Content -LiteralPath (Join-Path $reportedPath 'first-decision.json') -Raw | ConvertFrom-Json
        if ($decision.status -ne 'first_native_decision_only' -or
            $decision.native_runtime -ne 'webview2' -or !$decision.model_preferences_disabled) {
            throw 'Invalid first-decision envelope'
        }
        foreach ($mode in @('U0','U1','U2')) {
            $r = $decision.modes.$mode.first_decision
            if ($r.selected_protected -ne 4 -or !$r.same_owner -or !$r.remaining_review_blocks_direct_export -or $r.exported) {
                throw 'No exact scope-safe first-decision evidence'
            }
        }
        return
    }
    if ($Smoke) {
        $startup = Get-Content -LiteralPath (Join-Path $reportedPath 'startup-smoke.json') -Raw | ConvertFrom-Json
        if ($startup.status -ne 'native_startup_only' -or
            $startup.native_runtime -ne 'webview2' -or !$startup.model_preferences_disabled -or
            !$startup.modes.U0.direct_export_disabled -or $startup.modes.U0.grouped_view -or
            !$startup.modes.U1.direct_export_disabled -or !$startup.modes.U1.group_rendered -or
            !$startup.modes.U2.direct_export_disabled -or !$startup.modes.U2.group_rendered) {
            throw 'Incomplete native startup evidence'
        }
        return
    }
    $proof = Join-Path $reportedPath 'qualification.json'
    if (!(Test-Path -LiteralPath $proof)) { throw 'Missing native qualification receipt' }
    $receipt = Get-Content -LiteralPath $proof -Raw | ConvertFrom-Json
    if ($receipt.status -ne 'pass' -or $receipt.native_runtime -ne 'webview2' -or
        $receipt.model_calls -ne 0 -or @(Compare-Object @('U0', 'U1', 'U2') $receipt.modes).Count -ne 0) {
        throw 'Incomplete native qualification or prohibited model activity'
    }
} finally {
    Remove-Item -ErrorAction SilentlyContinue -Recurse -Force -LiteralPath $work
}
