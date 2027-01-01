param([Parameter(Mandatory)][string]$Application, [switch]$AllModels, [switch]$NemoEval, [switch]$S2, [string]$LegalAcceptanceFixture, [ValidateSet("cpu", "cuda")] [string]$Backend = "cuda")
Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'
if (!$IsWindows -or $env:GITHUB_ACTIONS -ne 'true' -or
    $env:RUNNER_ENVIRONMENT -ne 'github-hosted' -or !$env:RUNNER_TEMP) {
    throw 'The cold-cache probe runs only on an ephemeral hosted Windows runner.'
}
$app = (Get-Item -LiteralPath $Application).FullName
if ($S2 -and (!$NemoEval -or $Backend -ne 'cpu')) { throw 'S2 requires the standard-account CPU NeMo scenario.' }
if ($LegalAcceptanceFixture -and !$S2) { throw 'Legal acceptance requires the isolated S2 scenario.' }
if ($AllModels -and $NemoEval) { throw 'Qualification modes are mutually exclusive.' }
$legalReport = $null
$legalTarget = 'target/legal-acceptance-webview.json'
if ($LegalAcceptanceFixture) {
    # Never leave a stale pass or a missing infrastructure verdict when the
    # native probe cannot start. A product result is published only on exit
    # after the hosted account/cache/firewall checks and cleanup succeed.
    @{schema = 1; document = 'ACC-01'; stage = 'native_probe_not_completed'; passed = $false;
      verdict = 'infrastructure_failure'; failure_reason = 'native_probe_not_completed'} |
        ConvertTo-Json | Set-Content -LiteralPath $legalTarget -Encoding utf8NoBOM
}
$scenario = if ($S2) { 'nemo-s2' } elseif ($NemoEval) { 'nemo-evaluation' } elseif ($AllModels) { 'all-models' } else { 'default-no-llm' }
$work = Join-Path $env:RUNNER_TEMP ('pseudocraft-model-cache-' + $scenario + '-' + [Guid]::NewGuid().ToString('N'))
Write-Host "Native Windows cache qualification scenario: $scenario"
$profile = [Environment]::GetFolderPath('UserProfile')
if (![IO.Path]::IsPathRooted($profile)) { throw 'The runner user profile is unavailable.' }
$root = Join-Path $profile '.pseudocraft'
$models = Join-Path $root 'models'
$backup = Join-Path $root ('models-before-m8-' + [Guid]::NewGuid().ToString('N'))
$networkRule = 'PseudoCraft-M8-' + [Guid]::NewGuid().ToString('N')
$standard = $null
$standardPassword = $null
$cacheRecord = $null
$profileProof = 'pc-cache-' + [Guid]::NewGuid().ToString('N')
# The administrative parent only prepares files, toggles the scoped firewall rule and cleans up.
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
    if (!$NemoEval) {
        & $python @Arguments --models $models
        if ($LASTEXITCODE -ne 0) { throw "Native cache probe failed ($scenario, $Phase)." }
        return
    }

    if (!$elevated -or $null -eq $standard) { throw 'The hosted standard-account harness is not configured.' }
    $phaseDirectory = Join-Path $work $Phase
    New-Item -ItemType Directory -Path $phaseDirectory | Out-Null
    Grant-ProbeAccess $phaseDirectory $standard.SID Modify
    $Arguments[1] = Join-Path $work 'harness/scripts/windows-model-cache-e2e/run.py'
    $spec = Join-Path $phaseDirectory 'spec.json'
    $done = Join-Path $phaseDirectory 'completed.json'
    @{
        user_sid = $standard.SID.Value
        profile_proof = $profileProof
        phase = $Phase
        python = $python
        application = $app
        driver = $driver
        arguments = $Arguments
    } | ConvertTo-Json -Compress | Set-Content -LiteralPath $spec -Encoding utf8NoBOM
    $limited = Join-Path $work 'harness/scripts/windows-model-cache-e2e/run-limited.ps1'
    $powershell = Join-Path $env:SystemRoot 'System32/WindowsPowerShell/v1.0/powershell.exe'
    $call = "& '" + $limited.Replace("'", "''") + "' -Spec '" + $spec.Replace("'", "''") + "'; exit " + '$LASTEXITCODE'
    $encoded = [Convert]::ToBase64String([Text.Encoding]::Unicode.GetBytes($call))
    $code = [PseudoCraftStandardLaunch]::Run($standard.Name, $standardPassword, $powershell,
        ('-NoLogo -NoProfile -NonInteractive -EncodedCommand ' + $encoded), $phaseDirectory, 3030000)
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
        if ($LegalAcceptanceFixture) {
            # Only fixed, allowlisted tokens can cross out of the disposable profile.
            # Never copy stdout, exception messages, paths, or document content.
            try {
                $diagnostics = @(Get-Content -LiteralPath $probeLog | Where-Object {
                    $_ -cmatch '^PC_DIAG (button|type|locate|click|dialog|script|start|stop|legal_exercise|probe) (begin|ok|error) (none|Failure|RuntimeError|TimeoutError|OSError|ValueError|KeyError|TypeError|ProductFailure|other) (none|http_[0-9]{3}_(no_such_element|stale_element_reference|element_click_intercepted|invalid_argument|invalid_session_id|unknown_error|element_not_interactable|timeout)) (none_0|cache_[0-9]+|legal_[0-9]+|driver_[0-9]+)$' -or
                    $_ -cmatch '^PC_STATE (identity|card|other) [01]{5}$'
                })
                if ($diagnostics.Count) {
                    $diagnostics | Set-Content -LiteralPath "target/legal-v1-diagnostic-$Phase.txt" -Encoding ascii
                }
            } catch { Write-Warning 'Fixed diagnostic evidence could not be archived.' }
        }
        Get-Content -LiteralPath $probeLog | Where-Object {
            $_ -match '^Verified same-user standard Medium token: (python|edgedriver|pseudocraft)$' -or
            $_ -match '^PASS: native Windows cache (cold|offline); expected model hashes verified$' -or
            $_ -match '^PASS: native NeMo review \([a-z0-9_, -]+\), stages=\[[a-z0-9_'', ]+\]$' -or
            $_ -ceq 'PASS: native Windows legal acceptance ACC-01' -or
            $_ -match '^PASS: S2 portable model selection and CPU execution \((cold|offline)\)$' -or
            $_ -match '^Native cache (cold|offline): staged app processes after startup failure: (\d+|unavailable)$'
        } | Write-Host
    }
    if ($code -ne 0 -or $result.exit_code -ne 0 -or !$result.spec_read -or !$result.same_sid -or
        $result.administrator -ne $false -or $result.integrity -cne 'medium' -or
        $result.uac -cne 'enabled' -or !$result.same_profile -or !$result.profile_readable -or !$result.files) {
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
    if (!$NemoEval) {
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
    }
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
        if (!([Security.Principal.WindowsPrincipal]::new($identity)).IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)) {
            throw 'The hosted firewall and cleanup parent must be elevated.'
        }
        Add-Type -Path (Join-Path $PSScriptRoot 'standard-launch.cs')
        $name = 'pc' + [Guid]::NewGuid().ToString('N').Substring(0,16)
        $standardPassword = ConvertTo-SecureString (([Guid]::NewGuid().ToString('N') + 'Zx!7') + [Guid]::NewGuid().ToString('N')) -AsPlainText -Force
        $standard = New-LocalUser -Name $name -Password $standardPassword -Description 'Disposable PseudoCraft synthetic CI account'
        $users = [Security.Principal.SecurityIdentifier]::new('S-1-5-32-545')
        if (!((Get-LocalGroupMember -SID $users | ForEach-Object { $_.SID.Value }) -contains $standard.SID.Value)) {
            Add-LocalGroupMember -SID $users -Member $standard
        }
        $harness = Join-Path $work 'harness'
        New-Item -ItemType Directory -Path $harness | Out-Null
        Grant-ProbeAccess $harness $standard.SID ReadAndExecute
        # The exact staged executable receives only read and execute access for
        # this SID. The staged driver, signed above, inherits the same access.
        Grant-ProbeAccess (Split-Path -Parent $app) $standard.SID ReadAndExecute
        Grant-ProbeAccess $work $standard.SID ReadAndExecute
        $repoRoot = (Get-Item -LiteralPath (Join-Path $PSScriptRoot '../..')).FullName
        foreach ($relative in @(
            'scripts/windows-model-cache-e2e/run.py',
            'scripts/windows-model-cache-e2e/native_token.py',
            'scripts/windows-model-cache-e2e/run-limited.ps1',
            'scripts/windows-webview-e2e/run.py',
            'scripts/windows-webview-e2e/native-dialog.ps1',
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

    if ($LegalAcceptanceFixture) {
        $pin = '470d733f65ab9a344a8b495d87176353ed071d5d41d948ef7c7dd88a92504257'
        $pinnedInput = Get-Item -LiteralPath $LegalAcceptanceFixture
        if ($pinnedInput.Name -cne 'ACC-01.txt' -or $pinnedInput.PSIsContainer -or
            ($pinnedInput.Attributes -band [IO.FileAttributes]::ReparsePoint) -ne 0 -or
            (Get-FileHash -LiteralPath $pinnedInput.FullName).Hash -ine $pin) {
            throw 'The acceptance TXT is not the pinned fictional ACC-01 fixture.'
        }
        $gold = Get-Item -LiteralPath ([IO.Path]::ChangeExtension($pinnedInput.FullName, 'json'))
        if ($gold.PSIsContainer -or ($gold.Attributes -band [IO.FileAttributes]::ReparsePoint) -ne 0 -or
            (Get-FileHash -LiteralPath $gold.FullName).Hash -ine 'fabb2b5fd736521b21cc29935c2321733a765f39a3dc4dd23a0ac969f7cd83c5') {
            throw 'The acceptance annotations are not the pinned fictional ACC-01 oracle.'
        }
        $acceptanceScript = Join-Path $harness 'scripts/windows-legal-acceptance'
        $acceptanceFixture = Join-Path $harness 'acceptance'
        New-Item -ItemType Directory -Path $acceptanceScript,$acceptanceFixture | Out-Null
        Copy-Item -LiteralPath (Join-Path $repoRoot 'scripts/windows-legal-acceptance/run.py') -Destination $acceptanceScript
        Copy-Item -LiteralPath $pinnedInput.FullName,$gold.FullName -Destination $acceptanceFixture
    }
    $probe = Join-Path $PSScriptRoot 'run.py'
    $artifactScratch = Join-Path $work 'cache-evidence'
    New-Item -ItemType Directory -Path $artifactScratch | Out-Null
    if ($NemoEval) { Grant-ProbeAccess $artifactScratch $standard.SID Modify }
    $evidence = Join-Path $artifactScratch 'cache-times.json'
    $probeOptions = @()
    if ($NemoEval) { $probeOptions += @('--nemo-eval', '--backend', $Backend) }
    if ($S2) { $probeOptions += '--s2' }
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
        '--evidence', $evidence) + $probeOptions) -Phase 'cold'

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
    $offlineOptions = @($probeOptions)
    if ($LegalAcceptanceFixture) { $offlineOptions += '--legal-acceptance' }
    Invoke-CacheProbe -Arguments (@('-B', $probe, '--phase', 'offline', '--application', $app, '--driver', $driver,
        '--evidence', $evidence) + $offlineOptions) -Phase 'offline'
    if ($LegalAcceptanceFixture) {
        $uiProof = Join-Path $artifactScratch 'legal-acceptance-webview.json'
        $legalReport = Get-Content -Raw -LiteralPath $uiProof | ConvertFrom-Json
        if ($legalReport.schema -ne 1 -or $legalReport.document -cne 'ACC-01' -or
            $legalReport.verdict -cnotin @('pass','product_failure') -or
            ($legalReport.verdict -ceq 'pass' -and (!$legalReport.passed -or $legalReport.stage -cne 'complete')) -or
            ($legalReport.verdict -ceq 'product_failure' -and $legalReport.passed)) {
            throw 'The native legal probe returned an invalid verdict.'
        }
    }
    if ($S2) {
        # Transfer only the three pinned public model files to the native
        # qualification tests before deleting the disposable Windows profile.
        $registered = @(Get-CimInstance Win32_UserProfile | Where-Object { $_.SID -eq $standard.SID.Value })
        if ($registered.Count -ne 1) { throw 'The verified standard profile disappeared.' }
        $modelRoot = Join-Path $registered[0].LocalPath '.pseudocraft/models/gliner2'
        $pin = Get-Content -Raw -LiteralPath 'tools/nemo-compatible/gliner2-native-pack.json' | ConvertFrom-Json
        $fixture = Join-Path $env:RUNNER_TEMP 'pseudocraft-s2-verified-graphs'
        New-Item -ItemType Directory -Path $fixture | Out-Null
        foreach ($file in $pin.files) {
            $asset = Get-Item -LiteralPath (Join-Path $modelRoot "$($pin.version)/$($file.name)")
            if ($asset.Length -ne $file.bytes -or (Get-FileHash -LiteralPath $asset.FullName).Hash -ine $file.sha256) {
                throw 'Unexpected public model in native test handoff.'
            }
            Copy-Item -LiteralPath $asset.FullName -Destination $fixture
        }
    }
    if ($NemoEval) {
        # Only statuses and a model-file count, not the paths or mtime inventory.
        $cacheRecord = [ordered]@{
            git_sha = $env:GITHUB_SHA
            application_sha256 = (Get-FileHash -LiteralPath $app -Algorithm SHA256).Hash.ToLowerInvariant()
            verified_model_files = (Get-Content -Raw -LiteralPath $evidence | ConvertFrom-Json -AsHashtable).Count
            m8_default_cold = !$S2
            s2_default_cold = [bool]$S2
            backend = $Backend
            actual_auto_to_cpu_fallback = ($Backend -eq 'cuda')
            native_nemo_review_without_qwen = ($Backend -eq 'cpu')
            native_nemo_review_with_qwen_offline = (!$S2 -and $Backend -eq 'cpu')
            nemo_models = @(if (!$S2) { 'qwen2.5-1.5b'; 'qwen3-4b' })
            online_provisioning = $true
            offline_cache_reused = $true
        }
    }
} finally {
    try {
        Remove-NetFirewallRule -Name $networkRule -ErrorAction SilentlyContinue
        if (Get-NetFirewallRule -Name $networkRule -PolicyStore ActiveStore -ErrorAction SilentlyContinue) {
            throw 'The synthetic firewall rule was not removed.'
        }
        if ($isolated -and (Test-Path -LiteralPath $models)) {
            Remove-Item -Recurse -Force -LiteralPath $models
        }
        if ($saved) { Move-Item -LiteralPath $backup -Destination $models }
    } finally {
        try {
            if ($null -ne $standard) {
                $sid = $standard.SID.Value
                $found = Get-CimInstance Win32_UserProfile | Where-Object { $_.SID -eq $sid }
                try {
                    if ($null -ne $found) { Remove-CimInstance -InputObject $found }
                } finally {
                    Remove-LocalUser -SID $standard.SID
                }
                if ((Get-CimInstance Win32_UserProfile | Where-Object { $_.SID -eq $sid }) -or
                    (Get-LocalUser | Where-Object { $_.SID.Value -eq $sid })) {
                    throw 'The synthetic account or profile was not removed.'
                }
                Write-Host 'Standard account and profile removed.'
            }
        } finally {
            if ($null -ne $standardPassword) { $standardPassword.Dispose() }
            Remove-Item -Recurse -Force -LiteralPath $work
        }
    }
}

if ($null -ne $cacheRecord) {
    $cacheRecord.standard_account_cleaned_up = $true
    $cacheRecord.shared_standard_profile = $true
    $cacheRecord.firewall_rule_removed = $true
    $cacheRecord | ConvertTo-Json | Set-Content -LiteralPath 'target/eval-windows-model-cache.json' -Encoding utf8NoBOM
}

if ($null -ne $legalReport) {
    if ($env:GITHUB_SHA -cnotmatch '^[0-9a-f]{40}$') { throw 'Expected a pinned application revision.' }
    $legalReport | Add-Member -NotePropertyName candidate_sha -NotePropertyValue $env:GITHUB_SHA
    $legalReport | Add-Member -NotePropertyName application_sha256 -NotePropertyValue ((Get-FileHash -LiteralPath $app -Algorithm SHA256).Hash.ToLowerInvariant())
    $legalReport | ConvertTo-Json -Depth 5 | Set-Content -LiteralPath $legalTarget -Encoding utf8NoBOM
    Write-Host ('Legal WebView2 measured verdict: ' + $legalReport.verdict)
}
