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
# Use only the independently qualified gsudo release on the disposable runner.
function Grant-ProbeAccess([string]$Directory, [Security.Principal.SecurityIdentifier]$Sid,
                          [Security.AccessControl.FileSystemRights]$Rights) {
    $acl = Get-Acl -LiteralPath $Directory
    $rule = [Security.AccessControl.FileSystemAccessRule]::new(
        $Sid, $Rights, 'ContainerInherit,ObjectInherit', 'None', 'Allow')
    $acl.AddAccessRule($rule)
    Set-Acl -LiteralPath $Directory -AclObject $acl
}

function Invoke-CacheProbe([string[]]$Arguments, [string]$Phase) {
    # setup-python supplies the verified directory. PATH may resolve the
    # unavailable WindowsApps execution alias instead of the installed Python.
    if (![IO.Path]::IsPathRooted($env:pythonLocation)) { throw 'Hosted Python location is unavailable.' }
    $python = Join-Path $env:pythonLocation 'python.exe'
    if (!(Test-Path -LiteralPath $python -PathType Leaf) -or
        (((Get-Item -LiteralPath $python).Attributes -band [IO.FileAttributes]::ReparsePoint) -ne 0)) {
        throw 'Hosted Python is not a regular executable.'
    }
    $identity = [Security.Principal.WindowsIdentity]::GetCurrent()
    $principal = [Security.Principal.WindowsPrincipal]::new($identity)
    $elevated = $principal.IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)
    Write-Host "Cold-cache probe phase: $Phase; harness parent elevated: $elevated"
    if (!$NemoEval -or !$elevated) {
        & $python @Arguments
        if ($LASTEXITCODE -ne 0) { throw "Native cache probe failed ($scenario, $Phase)." }
        return
    }

    $gsudoArchive = Join-Path $work 'gsudo.portable.zip'
    $gsudoRoot = Join-Path $work 'gsudo'
    if ($Phase -eq 'cold') {
        Invoke-WebRequest -UseBasicParsing -Uri 'https://github.com/gerardog/gsudo/releases/download/v2.6.1/gsudo.portable.zip' -OutFile $gsudoArchive
        if ((Get-FileHash -LiteralPath $gsudoArchive -Algorithm SHA256).Hash -ine
            '21130bf178d7b9891207f00bff56f05b6b363ce9cec7b2d084e45fb12ee51f44') {
            throw 'Pinned gsudo archive SHA-256 mismatch.'
        }
        Expand-Archive -LiteralPath $gsudoArchive -DestinationPath $gsudoRoot
    }
    $gsudo = Join-Path $gsudoRoot 'x64/gsudo.exe'
    $phaseDirectory = Join-Path $work $Phase
    New-Item -ItemType Directory -Path $phaseDirectory | Out-Null
    Grant-ProbeAccess $phaseDirectory $identity.User Modify
    $Arguments[1] = Join-Path $work 'harness/scripts/windows-model-cache-e2e/run.py'
    $spec = Join-Path $phaseDirectory 'spec.json'
    $done = Join-Path $phaseDirectory 'completed.json'
    @{
        user_sid = $identity.User.Value
        profile = $profile
        python = $python
        application = $app
        driver = $driver
        arguments = $Arguments
    } | ConvertTo-Json -Compress | Set-Content -LiteralPath $spec -Encoding utf8NoBOM
    $limited = Join-Path $work 'harness/scripts/windows-model-cache-e2e/run-limited.ps1'
    $powershell = Join-Path $env:SystemRoot 'System32/WindowsPowerShell/v1.0/powershell.exe'
    $call = "& '" + $limited.Replace("'", "''") + "' -Spec '" + $spec.Replace("'", "''") + "'; exit " + '$LASTEXITCODE'
    $encoded = [Convert]::ToBase64String([Text.Encoding]::Unicode.GetBytes($call))
    $PSNativeCommandUseErrorActionPreference = $false
    & $gsudo --new --wait --integrity Medium $powershell -NoLogo -NoProfile -NonInteractive -EncodedCommand $encoded *> (Join-Path $work "gsudo-$Phase.log")
    $code = $LASTEXITCODE
    if (!(Test-Path -LiteralPath $done)) { throw "Medium cache probe did not return ($Phase, exit $code)." }
    $result = Get-Content -LiteralPath $done -Raw | ConvertFrom-Json
    if ($result.integrity -cnotin @('unavailable','low','medium','medium_plus','high','system','other') -or
        $result.uac -cnotin @('unavailable','disabled','enabled','unknown') -or
        $result.python -cnotin @('not_attempted','launch_failed','launched','timeout') -or
        ($result.exit_code -isnot [int] -and $result.exit_code -isnot [long])) { throw 'Unexpected cache bootstrap diagnostic.' }
    foreach ($key in @('spec_read','same_sid','administrator','same_profile','profile_readable','files')) {
        if ($null -ne $result.$key -and $result.$key -isnot [bool]) { throw 'Unexpected bootstrap diagnostic type.' }
    }
    Write-Host ('Cache bootstrap: ' + ($result | Select-Object spec_read,same_sid,administrator,integrity,uac,same_profile,profile_readable,files,python,exit_code | ConvertTo-Json -Compress))
    $probeLog = Join-Path $phaseDirectory 'probe.log'
    if (Test-Path -LiteralPath $probeLog) {
        Get-Content -LiteralPath $probeLog | Where-Object {
            $_ -match '^Verified same-user standard Medium token: (python|edgedriver|pseudocraft)$' -or
            $_ -match '^PASS: native Windows cache (cold|offline); expected model hashes verified$' -or
            $_ -match '^PASS: native NeMo review \([a-z0-9_, -]+\), stages=\[[a-z0-9_'', ]+\]$' -or
            $_ -match '^Native cache (cold|offline): staged app processes after startup failure: (\d+|unavailable)$'
        } | Write-Host
    }
    if ($code -ne 0 -or $result.exit_code -ne 0) {
        $probeErrors = Join-Path $phaseDirectory 'probe-errors.log'
        if (Test-Path -LiteralPath $probeErrors) {
            Get-Content -LiteralPath $probeErrors | Where-Object {
                $_ -match '^run\.Failure: WebDriver HTTP \d{3}: session not created \([a-z0-9_]+\)$' -or
                $_ -match '^run\.Failure: native (token inspection failed|token not standard Medium|process SID or profile mismatch): (python|edgedriver|pseudocraft)$' -or
                $_ -match '^run\.Failure: (the staged application was already running|expected one live staged application|native WebDriver did not start|model SHA-256 differs|model size differs)$'
            } | Write-Host
        }
        throw "Medium native cache probe failed ($scenario, $Phase)."
    }
}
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
        (Get-Item -LiteralPath $driver).VersionInfo.ProductVersion -notmatch ('^' + [Regex]::Escape($version) + '(?:$|\s)')) {
        throw 'EdgeDriver signature or native WebView2 version is wrong.'
    }

    if ($NemoEval) {
        $identity = [Security.Principal.WindowsIdentity]::GetCurrent()
        $harness = Join-Path $work 'harness'
        New-Item -ItemType Directory -Path $harness | Out-Null
        Grant-ProbeAccess $harness $identity.User ReadAndExecute
        # The exact staged executable receives only read and execute access for
        # this SID. The staged driver, signed above, inherits the same access.
        Grant-ProbeAccess (Split-Path -Parent $app) $identity.User ReadAndExecute
        Grant-ProbeAccess $work $identity.User ReadAndExecute
        $repoRoot = (Get-Item -LiteralPath (Join-Path $PSScriptRoot '../..')).FullName
        foreach ($relative in @(
            'scripts/windows-model-cache-e2e/run.py',
            'scripts/windows-model-cache-e2e/native_token.py',
            'scripts/windows-model-cache-e2e/run-limited.ps1',
            'scripts/windows-webview-e2e/run.py',
            'scripts/windows-nemo-e2e/run.py',
            'scripts/windows-nemo-e2e/short-source.txt',
            'tools/m2/local-model.sha256',
            'tools/m3b/ocr-model-release.json',
            'tools/m8/contextual-model.json',
            'tools/nemo-compatible/gliner2-native-pack.json',
            'tools/nemo-compatible/qwen3-4b-2507.json'
        )) {
            $destination = Join-Path $harness $relative
            New-Item -ItemType Directory -Force -Path (Split-Path -Parent $destination) | Out-Null
            Copy-Item -LiteralPath (Join-Path $repoRoot $relative) -Destination $destination
        }
    }

    $probe = Join-Path $PSScriptRoot 'run.py'
    $artifactScratch = Join-Path $work 'cache-evidence'
    New-Item -ItemType Directory -Path $artifactScratch | Out-Null
    if ($NemoEval) { Grant-ProbeAccess $artifactScratch $identity.User Modify }
    $evidence = Join-Path $artifactScratch 'cache-times.json'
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
    Invoke-CacheProbe -Arguments (@('-B', $probe, '--phase', 'cold', '--application', $app, '--driver', $driver,
        '--models', $models, '--evidence', $evidence) + $probeOptions) -Phase 'cold'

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
    Invoke-CacheProbe -Arguments (@('-B', $probe, '--phase', 'offline', '--application', $app, '--driver', $driver,
        '--models', $models, '--evidence', $evidence) + $probeOptions) -Phase 'offline'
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
