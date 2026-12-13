param([switch]$Reg04, [switch]$Identity)
if ($Reg04 -and $Identity) { throw "Select one native S2 scenario." }
$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $false
if (!$IsWindows -or $env:GITHUB_ACTIONS -ne 'true' -or
    $env:RUNNER_ENVIRONMENT -ne 'github-hosted' -or (git rev-parse HEAD) -cne $env:CANDIDATE_SHA) {
    throw 'The native S2 check requires the pinned candidate on a hosted Windows runner.'
}
$target = 'x86_64-pc-windows-msvc'
$env:RUSTUP_TOOLCHAIN = "1.95.0-$target"
$env:LIBCLANG_PATH = 'C:\Program Files\LLVM\bin'
$vc = & ./scripts/select-windows-build-tools.ps1
$env:CMAKE_GENERATOR = 'Ninja'
$env:CMAKE_C_COMPILER = $vc.Compiler.Replace('\', '/')
$env:CMAKE_CXX_COMPILER = $env:CMAKE_C_COMPILER
$env:CMAKE_LINKER = $vc.Linker.Replace('\', '/')
$env:CARGO_TARGET_X86_64_PC_WINDOWS_MSVC_LINKER = $vc.Linker
$env:PSEUDOCRAFT_NEMO_TEST_GRAPH_DIR = Join-Path $env:RUNNER_TEMP 'pseudocraft-s2-verified-graphs'
$env:PSEUDOCRAFT_NEMO_TEST_ORT_DLL = Join-Path $PWD 'target/ort/onnxruntime.dll'
$case = 's2_portable_live_cpu_publish_and_restore'
if ($Reg04) {
    $case = 's2_portable_known_critical_regression_reg04'
    $env:PSEUDOCRAFT_S2_TEST_CORPUS = Join-Path $env:RUNNER_TEMP 'pseudocraft-s2-frozen-reg04'
    python -B scripts/prepare-s2-reg04.py $env:PSEUDOCRAFT_S2_TEST_CORPUS
    if ($LASTEXITCODE -ne 0) { throw 'Cannot prepare the frozen public witness.' }
}
if ($Identity) {
    $case = 's2_identity_qualification::s2_public_identity_review_qualification'
    $env:PSEUDOCRAFT_S2_TEST_IDENTITY_CORPUS = Join-Path $env:RUNNER_TEMP 'pseudocraft-s2-identity-public'
    python -B scripts/prepare-s2-identity.py $env:PSEUDOCRAFT_S2_TEST_IDENTITY_CORPUS
    if ($LASTEXITCODE -ne 0) { throw 'Cannot prepare the frozen public identity fixtures.' }
}
$test = "experimental::nemo_engine::tests::$case"
$harness = @('--ignored', '--exact')
if ($Identity) { $harness += '--nocapture' }
$result = & cargo test --locked --release -p anonymapp --bin pseudocraft --features s2-portable --target $target $test -- @harness 2>&1
$code = $LASTEXITCODE
$log = $result | Out-String
"Candidate $env:CANDIDATE_SHA; native scenario $case" | Add-Content -LiteralPath $env:GITHUB_STEP_SUMMARY
if ($code -eq 0 -and $log -match 'test result: ok\. 1 passed; 0 failed') {
    if ($Identity) {
        $summary = [regex]::Matches($log, '(?m)^S2_IDENTITY_QUALIFICATION (.+)$')
        if ($summary.Count -ne 1) { throw 'Missing synthetic aggregate identity report.' }
        $json = $summary[0].Groups[1].Value.Trim()
        $data = $json | ConvertFrom-Json
        if ($data.scope -cne 'public_synthetic_dev_reg' -or $data.counts.documents_examined -ne 26) {
            throw 'Unexpected scope of synthetic identity report.'
        }
        Set-Content -LiteralPath target/s2-identity-qualification.json -Value $json -Encoding utf8NoBOM
        Write-Host "S2_IDENTITY_QUALIFICATION $json"
        Add-Content -LiteralPath $env:GITHUB_STEP_SUMMARY -Value @('```json', $json, '```')
    }
    'Native scenario passed.' | Add-Content -LiteralPath $env:GITHUB_STEP_SUMMARY
} elseif ($Reg04 -and $code -eq 101 -and $log -match 'test result: FAILED\. 0 passed; 1 failed' -and
          $log -match 'known critical REG-04 omission in the S2 export') {
    'Known REG-04 critical omission reproduced; S0 comparator and both round-trips passed. Confidentiality is not qualified.' |
        Add-Content -LiteralPath $env:GITHUB_STEP_SUMMARY
    throw 'Known critical REG-04 omission remains visible and blocking.'
} else {
    $result | ForEach-Object { Write-Host "$_" }
    throw "Unexpected native S2 failure or missing test: $case ($code)."
}
