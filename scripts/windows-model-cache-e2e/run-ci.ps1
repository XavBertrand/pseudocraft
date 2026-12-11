param([Parameter(Mandatory)][string]$Application, [switch]$AllModels, [switch]$NemoEval, [ValidateSet("cpu", "cuda")] [string]$Backend = "cuda")
Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'
if (!$IsWindows -or $env:GITHUB_ACTIONS -ne 'true' -or
    $env:RUNNER_ENVIRONMENT -ne 'github-hosted' -or !$env:RUNNER_TEMP) {
    throw 'The cold-cache probe runs only on an ephemeral hosted Windows runner.'
}
$app = (Get-Item -LiteralPath $Application).FullName
if ($AllModels -and $NemoEval) { throw 'Qualification modes are mutually exclusive.' }
$scenario = if ($NemoEval) { 'nemo-evaluation' } elseif ($AllModels) { 'all-models' } else { 'default-no-llm' }
$work = Join-Path $env:RUNNER_TEMP ('pseudocraft-model-cache-' + $scenario + '-' + [Guid]::NewGuid().ToString('N'))
Write-Host "Native Windows cache qualification scenario: $scenario"
$profile = [Environment]::GetFolderPath('UserProfile')
if (![IO.Path]::IsPathRooted($profile)) { throw 'The runner user profile is unavailable.' }
$root = Join-Path $profile '.pseudocraft'
$models = Join-Path $root 'models'
$backup = Join-Path $root ('models-before-m8-' + [Guid]::NewGuid().ToString('N'))
$networkRule = 'PseudoCraft-M8-' + [Guid]::NewGuid().ToString('N')
$saved = $false
$isolated = $false
New-Item -ItemType Directory -Path $work | Out-Null
try {
    foreach ($path in @($root, $models)) {
        if ((Test-Path -LiteralPath $path) -and
            (((Get-Item -LiteralPath $path).Attributes -band [IO.FileAttributes]::ReparsePoint) -ne 0)) {
            throw 'The hosted model cache path is redirected.'
        }
    }
    if (Test-Path -LiteralPath $models) {
        Move-Item -LiteralPath $models -Destination $backup
        $saved = $true
    }
    $isolated = $true
    $runtime = @(Get-ChildItem -LiteralPath "${env:ProgramFiles(x86)}/Microsoft/EdgeWebView/Application" -Filter msedgewebview2.exe -Recurse -File |
        Where-Object { $_.Directory.Name -match '^\d+\.\d+\.\d+\.\d+$' } |
        Sort-Object { [Version]$_.Directory.Name } -Descending)
    if (!$runtime.Count) { throw 'Installed Evergreen WebView2 was not found.' }
    $version = $runtime[0].Directory.Name
    Write-Host "Cold-cache probe Evergreen WebView2 version: $version"
    $zip = Join-Path $work 'edgedriver.zip'
    Invoke-WebRequest -Uri "https://msedgedriver.microsoft.com/$version/edgedriver_win64.zip" -OutFile $zip -TimeoutSec 60
    Expand-Archive -LiteralPath $zip -DestinationPath $work
    $driver = Join-Path $work 'msedgedriver.exe'
    $signature = Get-AuthenticodeSignature -LiteralPath $driver
    if ($signature.Status -ne 'Valid' -or $signature.SignerCertificate.Subject -notmatch '(^|, )O=Microsoft Corporation(,|$)' -or
        (& $driver --version) -notmatch [Regex]::Escape($version)) {
        throw 'EdgeDriver signature or native WebView2 version is wrong.'
    }

    $probe = Join-Path $PSScriptRoot 'run.py'
    $evidence = Join-Path $work 'cache-times.json'
    $probeOptions = @()
    if ($NemoEval) { $probeOptions += @('--nemo-eval', '--backend', $Backend) }
    if ($AllModels) {
        # Configure opt-ins before first launch; never copy any weights into this cache.
        $settings = Join-Path $models 'settings'
        New-Item -ItemType Directory -Path $settings -Force | Out-Null
        $preferences = @{
            automatic_downloads = $true
            provision_orientation = $true
            provision_tables = $true
            contextual_enabled = $true
            augmentation_enabled = $true
        }
        $preferences | ConvertTo-Json -Compress |
            Set-Content -LiteralPath (Join-Path $settings 'models.json') -Encoding utf8NoBOM
        $probeOptions += '--all-models'
    }
    py -3 $probe --phase cold --application $app --driver $driver --models $models --evidence $evidence @probeOptions
    if ($LASTEXITCODE -ne 0) { throw "Cold startup did not provision the pinned models ($scenario)." }

    # Constrain only this exact staged executable, and never disable host-wide networking.
    $networkProfiles = @(Get-NetConnectionProfile | ForEach-Object {
        if ($_.NetworkCategory -eq 'DomainAuthenticated') { 'Domain' } else { [string]$_.NetworkCategory }
    } | Sort-Object -Unique)
    $activeFirewall = @(Get-NetFirewallProfile -PolicyStore ActiveStore | Where-Object { $_.Name -in $networkProfiles })
    if (!$networkProfiles.Count -or $activeFirewall.Count -ne $networkProfiles.Count -or
        @($activeFirewall | Where-Object { $_.Enabled -ne 'True' }).Count) {
        throw 'The active Windows Firewall profiles cannot establish an offline app run.'
    }
    New-NetFirewallRule -Name $networkRule -DisplayName 'PseudoCraft ephemeral cache probe' -Program $app -Direction Outbound -Action Block -Profile Any | Out-Null
    $rule = Get-NetFirewallRule -Name $networkRule -PolicyStore ActiveStore
    if ($rule.Action -ne 'Block' -or $rule.Enabled -ne 'True' -or
        ($rule | Get-NetFirewallApplicationFilter).Program -ine $app) {
        throw 'The staged application is not covered by the offline rule.'
    }
    py -3 $probe --phase offline --application $app --driver $driver --models $models --evidence $evidence @probeOptions
    if ($LASTEXITCODE -ne 0) { throw "Offline restart did not reuse the model cache ($scenario)." }
    if ($NemoEval) {
        # Only statuses and a model-file count, not the paths or mtime inventory.
        $record = [ordered]@{
            git_sha = $env:GITHUB_SHA
            application_sha256 = (Get-FileHash -LiteralPath $app -Algorithm SHA256).Hash.ToLowerInvariant()
            verified_model_files = (Get-Content -Raw -LiteralPath $evidence | ConvertFrom-Json -AsHashtable).Count
            m8_default_cold = $true
            backend = $Backend
            actual_auto_to_cpu_fallback = ($Backend -eq 'cuda')
            native_nemo_review_without_qwen = ($Backend -eq 'cpu')
            native_nemo_review_with_qwen_offline = ($Backend -eq 'cpu')
            nemo_models = @('qwen2.5-1.5b', 'qwen3-4b')
            online_provisioning = $true
            offline_cache_reused = $true
        }
        $record | ConvertTo-Json | Set-Content -LiteralPath 'target/eval-windows-model-cache.json' -Encoding utf8NoBOM
    }
} finally {
    Remove-NetFirewallRule -Name $networkRule -ErrorAction SilentlyContinue
    if ($isolated -and (Test-Path -LiteralPath $models)) {
        Remove-Item -Recurse -Force -LiteralPath $models
    }
    if ($saved) { Move-Item -LiteralPath $backup -Destination $models }
    Remove-Item -Recurse -Force -LiteralPath $work
}
