param([switch]$CompactOnly, [switch]$Qwen3)

if ($Qwen3 -and !$CompactOnly) { throw 'Qwen3 can only run the two compact witnesses.' }

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $true
if (!$IsWindows -or $env:RUNNER_ENVIRONMENT -ne 'github-hosted' -or
    $env:GITHUB_ACTIONS -ne 'true' -or !$env:RUNNER_TEMP) {
    throw 'The offline probe requires an ephemeral GitHub-hosted Windows runner.'
}
$root = Join-Path $env:RUNNER_TEMP 'pseudocraft-nemo-n78'
$models = Join-Path ([Environment]::GetFolderPath('UserProfile')) '.pseudocraft/models'
$program = New-Item -ItemType Directory -Path (Join-Path $root 'stage')
$app = Join-Path $program.FullName 'PseudoCraft-TXT-EXPERIMENTAL.exe'
$appAssets = New-Item -ItemType Directory -Path (Join-Path $program.FullName 'assets')
Copy-Item -LiteralPath 'target/x86_64-pc-windows-msvc/release/pseudocraft.exe' -Destination $app
$runtime = (Get-Content tools/m2/runtime-assets.json -Raw | ConvertFrom-Json -AsHashtable).windows
$runtimeZip = Join-Path $root 'ort.zip'
Invoke-WebRequest -Uri $runtime.url -OutFile $runtimeZip -TimeoutSec 120
if ((Get-FileHash -LiteralPath $runtimeZip -Algorithm SHA256).Hash -ine $runtime.archive_sha256) {
    throw 'ONNX Runtime wheel checksum mismatch.'
}
$expanded = Join-Path $root 'ort'
Expand-Archive -LiteralPath $runtimeZip -DestinationPath $expanded
foreach ($file in $runtime.files.Keys) {
    $part = Join-Path $expanded $file
    if ((Get-FileHash -LiteralPath $part -Algorithm SHA256).Hash -ine $runtime.files[$file]) {
        throw 'ONNX Runtime file checksum mismatch.'
    }
    if ($file.EndsWith('.dll')) { Copy-Item -LiteralPath $part -Destination $appAssets.FullName }
}
$probe = Join-Path $PSScriptRoot 'run.py'
$build = & cargo test --locked -p anonymapp --features experimental,nemo-qualification --bin pseudocraft --target x86_64-pc-windows-msvc --release --no-run --message-format json-render-diagnostics
$testBinaries = @($build | ForEach-Object {
    $record = $_ | ConvertFrom-Json
    if ($record.reason -eq 'compiler-artifact' -and $record.target.name -eq 'pseudocraft' -and
        $record.profile.test -and $record.executable) { $record.executable }
})
if ($testBinaries.Count -ne 1) { throw 'Expected exactly one native test executable.' }
# The firewall requires a native fully qualified executable path. Cargo emits
# its target path as JSON and can retain forward slashes from CARGO_TARGET_DIR.
# Stage the identical test image under a short path, just like the app.
$builtTest = Get-Item -LiteralPath ([IO.Path]::GetFullPath([string]$testBinaries[0]))
$testExe = Join-Path $program.FullName 'nemo-test.exe'
Copy-Item -LiteralPath $builtTest.FullName -Destination $testExe
$testExe = (Get-Item -LiteralPath $testExe).FullName
$testHash = (Get-FileHash -LiteralPath $testExe -Algorithm SHA256).Hash
if ($testHash -ine (Get-FileHash -LiteralPath $builtTest.FullName -Algorithm SHA256).Hash) {
    throw 'The staged test executable differs from the native Cargo test binary.'
}
if ($testExe -notmatch '^[A-Za-z]:\\' -or $testExe.Contains('/')) {
    throw 'The staged test executable is not at an absolute native Windows path.'
}
$evidence = (Resolve-Path -LiteralPath 'target/nemo-windows-evidence').Path
$backup = $models + '.before-' + [Guid]::NewGuid().ToString('N')
$networkRule = 'PseudoCraft-N78-' + [Guid]::NewGuid().ToString('N')
$testRule = $networkRule + '-tests'
$saved = $false
$isolated = $false
try {
    foreach ($path in @((Split-Path $models -Parent), $models)) {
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
    # Safe hosted probe: scope the rule to the exact staged app, never host-wide.
    $networkProfiles = @(Get-NetConnectionProfile | ForEach-Object {
        if ($_.NetworkCategory -eq 'DomainAuthenticated') { 'Domain' } else { [string]$_.NetworkCategory }
    } | Sort-Object -Unique)
    $activeFirewall = @(Get-NetFirewallProfile -PolicyStore ActiveStore | Where-Object { $_.Name -in $networkProfiles })
    if (!$networkProfiles.Count -or $activeFirewall.Count -ne $networkProfiles.Count -or
        @($activeFirewall | Where-Object { $_.Enabled -ne 'True' }).Count) {
        throw 'The active Windows Firewall profiles cannot establish an offline app run.'
    }
    $qwenPin = Get-Content -LiteralPath 'tools/m8/contextual-model.json' -Raw | ConvertFrom-Json
    $failed = [Collections.Generic.List[string]]::new()
    # Independent of the renderer, picker, EdgeDriver, and application model cache.
    try {
        New-NetFirewallRule -Name $testRule -DisplayName 'PseudoCraft N7/N8 native tests' -Program $testExe -Direction Outbound -Action Block -Profile Any | Out-Null
        $rule = Get-NetFirewallRule -Name $testRule -PolicyStore ActiveStore
        if ($rule.Action -ne 'Block' -or $rule.Enabled -ne 'True' -or
            ($rule | Get-NetFirewallApplicationFilter).Program -ine $testExe) {
            throw 'The test executable is not covered by the offline rule.'
        }
        $env:PSEUDOCRAFT_NEMO_TEST_GRAPH_DIR = Join-Path $root 'graphs'
        if ($Qwen3) {
            $qwen3Pin = Get-Content -LiteralPath 'tools/nemo-compatible/qwen3-4b-2507.json' -Raw | ConvertFrom-Json
            $env:PSEUDOCRAFT_NEMO_TEST_QWEN3 = Join-Path $root ('assets/' + $qwen3Pin.file)
        } else {
            $env:PSEUDOCRAFT_NEMO_TEST_QWEN = Join-Path $root ('assets/' + $qwenPin.file)
        }
        $env:PSEUDOCRAFT_NEMO_TEST_ORT_DLL = Join-Path $appAssets.FullName 'onnxruntime.dll'
        $checks = @(
            @{
                stem = 'native-round-trip'
                suffix = 'native_nemo_export_restores_exactly'
                marker = 'native_nemo_export_restores_exactly: preview, write, reopen and restore checked'
            },
            @{
                stem = 'native-truncation-refusal'
                suffix = 'native_nemo_truncated_augmentation_refuses_export'
                marker = 'native_nemo_truncated_augmentation_refuses_export: refused without writing'
            }
            @{
                stem = 'native-long-qwen-diagnostic'
                suffix = 'native_nemo_long_qwen_diagnostic'
                marker = 'native_nemo_long_qwen_diagnostic: measured without exporting'
            }
        )
        if ($CompactOnly) {
            $checks = @(@{
                stem = 'native-qwen-compact'
                suffix = 'native_nemo_qwen_compact_qualification'
                marker = 'native_nemo_qwen_compact_qualification: measured both witnesses'
            })
        }
        foreach ($check in $checks) {
            try {
                $testName = 'experimental::nemo_engine::tests::' + $check.suffix
                # Keep libtest's streams open until the native process has really exited.
                $stdout = Join-Path $root ($check.stem + '.stdout')
                $stderr = Join-Path $root ($check.stem + '.stderr')
                $process = Start-Process -FilePath $testExe -ArgumentList @($testName, '--exact', '--ignored', '--nocapture') `
                    -RedirectStandardOutput $stdout -RedirectStandardError $stderr -NoNewWindow -Wait -PassThru
                $result = Get-Content -LiteralPath $stdout -Raw
                $diagnostics = @(Get-Content -LiteralPath $stderr | Where-Object {
                    $_ -match '^Windows NeMo synthetic qualification: '
                } | ForEach-Object { $_ -replace '^Windows NeMo synthetic qualification: ', '' })
                $diagnostics | ForEach-Object { Write-Host "Windows NeMo synthetic qualification: $_" }
                Write-Host $result
                $proof = [ordered]@{
                    candidate = $env:GITHUB_SHA
                    exact_test = $testName
                    offline_outbound_test_rule = $true
                    test_sha256 = $testHash.ToLowerInvariant()
                    diagnostics = $diagnostics
                    passed = $false
                }
                if ($process.ExitCode -ne 0 -or
                    $result -notmatch 'test result: ok\. 1 passed; 0 failed' -or
                    $result -notmatch [Regex]::Escape($check.marker)) {
                    $proof | ConvertTo-Json -Depth 4 | Set-Content -LiteralPath (Join-Path $evidence ($check.stem + '.json')) -Encoding utf8NoBOM
                    throw 'The exact native Windows test did not pass.'
                }
                if ($check.stem -in @('native-round-trip', 'native-long-qwen-diagnostic')) {
                    $calls = @($diagnostics | Where-Object { $_.StartsWith('qwen_call=') } |
                        ForEach-Object { $_.Substring('qwen_call='.Length) | ConvertFrom-Json })
                    if (!@($calls | Where-Object { $_.phase -eq 'validation' }).Count -or
                        !@($calls | Where-Object { $_.phase -eq 'augmentation' }).Count) {
                        $proof | ConvertTo-Json -Depth 4 | Set-Content -LiteralPath (Join-Path $evidence ($check.stem + '.json')) -Encoding utf8NoBOM
                        throw 'Expected independent diagnostics for both real Qwen phases.'
                    }
                }
                $proof['passed'] = $true
                if ($check.stem -eq 'native-round-trip') {
                    $attribution = @($result -split '\r?\n' | Where-Object { $_.StartsWith('native_nemo_short_attribution=') })
                    if ($attribution.Count -ne 1) { throw 'Missing unique short-witness attribution proof.' }
                    $proof['attribution'] = $attribution[0].Substring('native_nemo_short_attribution='.Length) | ConvertFrom-Json
                    $proof['native_export_and_restoration'] = $true
                    $proof['fixture_sha256'] = (Get-FileHash -LiteralPath (Join-Path $PSScriptRoot 'short-source.txt') -Algorithm SHA256).Hash.ToLowerInvariant()
                } elseif ($check.stem -eq 'native-truncation-refusal') {
                    $proof['truncation_refused_without_writing'] = $true
                } elseif ($check.stem -eq 'native-qwen-compact') {
                    $rows = @($result -split '\r?\n' | Where-Object { $_.StartsWith('native_nemo_qwen_compact_verdict=') })
                    if ($rows.Count -ne 1) { throw 'Expected a unique compact Qwen verdict.' }
                    $verdict = $rows[0].Substring('native_nemo_qwen_compact_verdict='.Length) | ConvertFrom-Json
                    $calls = @($diagnostics | Where-Object { $_.StartsWith('qwen_call=') } |
                        ForEach-Object { $_.Substring('qwen_call='.Length) | ConvertFrom-Json -AsHashtable })
                    $strict = $calls.Count -ge 4 -and !@($calls | Where-Object {
                        $_['result']['real_inference'] -ne $true -or $_['result']['strict_json'] -ne $true -or
                        $_['result']['schema_ok'] -ne $true -or $_['result']['finish'] -ne 'stop'
                    }).Count
                    if ($Qwen3) {
                        $proof['model'] = $qwen3Pin
                        $proof['windows_memory_metric'] = 'Cumulative process peak working set; not per allocation or per witness'
                    }
                    $proof['compact'] = $verdict
                    $proof['all_calls_strict_json'] = $strict
                    $proof['passed'] = ($verdict.go -eq $true) -and $strict
                    if (!$proof['passed']) { $failed.Add('compact Qwen business criteria (NO-GO)') }
                } else {
                    $proof['grounding_diagnostic_only_no_export_requested'] = $true
                }
                $proof | ConvertTo-Json -Depth 8 | Set-Content -LiteralPath (Join-Path $evidence ($check.stem + '.json')) -Encoding utf8NoBOM
            } catch {
                $failed.Add($check.stem)
                Write-Host "Native NeMo qualification failed ($($check.stem)): $_"
            }
        }
    } catch {
        $failed.Add('native NeMo export and restoration')
        Write-Host "Native NeMo qualification failed: $_"
    }

    if ($CompactOnly) {
        if ($failed.Count) { throw ('Focused compact qualification failed: ' + ($failed -join '; ')) }
        return
    }

    try {
        $webview = @(Get-ChildItem -LiteralPath "${env:ProgramFiles(x86)}/Microsoft/EdgeWebView/Application" -Filter msedgewebview2.exe -Recurse -File |
            Where-Object { $_.Directory.Name -match '^\d+\.\d+\.\d+\.\d+$' } |
            Sort-Object { [Version]$_.Directory.Name } -Descending)
        if (!$webview.Count) { throw 'Installed Evergreen WebView2 not found.' }
        $version = $webview[0].Directory.Name
        $zip = Join-Path $root 'edgedriver.zip'
        Invoke-WebRequest -Uri "https://msedgedriver.microsoft.com/$version/edgedriver_win64.zip" -OutFile $zip -TimeoutSec 60
        Expand-Archive -LiteralPath $zip -DestinationPath $root
        $driver = Join-Path $root 'msedgedriver.exe'
        $signature = Get-AuthenticodeSignature -LiteralPath $driver
        if ($signature.Status -ne 'Valid' -or $signature.SignerCertificate.Subject -notmatch '(^|, )O=Microsoft Corporation(,|$)' -or
            (& $driver --version) -notmatch [Regex]::Escape($version)) {
            throw 'EdgeDriver signature or native WebView2 version is wrong.'
        }
        # Prove M8 works by default on the same binary before touching its preferences.
        python -B $probe --scenario m8 --application $app --driver $driver --work $root --evidence $evidence
        $graphCache = New-Item -ItemType Directory -Path (Join-Path $models 'gliner2/fp32-v1') -Force
        foreach ($file in 'encoder.onnx', 'head.onnx', 'tokenizer.json') {
            Copy-Item -LiteralPath (Join-Path $root ('graphs/' + $file)) -Destination $graphCache.FullName
        }
        $qwen = New-Item -ItemType Directory -Path (Join-Path $models $qwenPin.version) -Force
        Copy-Item -LiteralPath (Join-Path $root ('assets/' + $qwenPin.file)) -Destination $qwen.FullName
        $settings = New-Item -ItemType Directory -Force -Path (Join-Path $models 'settings')
        New-NetFirewallRule -Name $networkRule -DisplayName 'PseudoCraft N7/N8 synthetic qualification' -Program $app -Direction Outbound -Action Block -Profile Any | Out-Null
        $rule = Get-NetFirewallRule -Name $networkRule -PolicyStore ActiveStore
        if ($rule.Action -ne 'Block' -or $rule.Enabled -ne 'True' -or
            ($rule | Get-NetFirewallApplicationFilter).Program -ine $app) {
            throw 'The staged application is not covered by the offline rule.'
        }
        foreach ($profile in 'reference', 'legal_fr') {
            @{
                automatic_downloads = $false
                contextual_enabled = $false
                detection_engine = 'nemo'
                nemo_profile = $profile
                nemo_llm = 'qwen_2_5_1_5b'
            } | ConvertTo-Json -Compress |
                Set-Content -LiteralPath (Join-Path $settings.FullName 'models.json') -Encoding utf8NoBOM
            python -B $probe --scenario $profile --application $app --driver $driver --work $root --evidence $evidence
        }
    } catch {
        $failed.Add('native WebView2')
        Write-Host "WebView2 qualification failed: $_"
    }
    if ($failed.Count) {
        throw ('Required Windows qualifications failed: ' + ($failed -join '; '))
    }
} finally {
    Remove-NetFirewallRule -Name $testRule -ErrorAction SilentlyContinue
    Remove-NetFirewallRule -Name $networkRule -ErrorAction SilentlyContinue
    if ($isolated -and (Test-Path -LiteralPath $models)) { Remove-Item -Recurse -Force -LiteralPath $models }
    if ($saved) { Move-Item -LiteralPath $backup -Destination $models }
}
