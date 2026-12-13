param(
    [Parameter(Mandatory)][string]$Source,
    [Parameter(Mandatory)][ValidateSet('develop','candidate')][string]$Revision,
    [string]$CandidateSha,
    [Parameter(Mandatory)][string]$ReportDirectory
)
$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $true
if (!$IsWindows -or $env:GITHUB_ACTIONS -cne 'true' -or $env:RUNNER_ENVIRONMENT -cne 'github-hosted') {
    throw 'Use an ephemeral hosted Windows runner for native acceptance.'
}
$Source = (Resolve-Path -LiteralPath $Source).Path
$suite = $PSScriptRoot
$ReportDirectory = (New-Item -ItemType Directory -Force -Path $ReportDirectory).FullName
$referenceSha = '1aeb67545bd7e5f0f34f7b537db7d541a3f1343b'
if ($Revision -ceq 'candidate') {
    if ($CandidateSha -cnotmatch '^[0-9a-f]{40}$') { throw 'A pinned, full candidate SHA is required.' }
    $sha = $CandidateSha
} else {
    if ($CandidateSha) { throw 'The reference SHA may not be overridden.' }
    $sha = $referenceSha
}
if ((git -C $Source rev-parse HEAD) -cne $sha -or (git -C $Source status --porcelain --untracked-files=no)) {
    throw 'The acceptance runner requires a clean pinned engine checkout.'
}
$root = (New-Item -ItemType Directory -Path (Join-Path $env:RUNNER_TEMP ('legal-acceptance-v2-' + [Guid]::NewGuid()))).FullName
$env:PSEUDOCRAFT_LEGAL_ACCEPTANCE_INPUT = Join-Path $root 'corpus'
python -B (Join-Path $suite 'corpus.py') build --out $env:PSEUDOCRAFT_LEGAL_ACCEPTANCE_INPUT
$corpusManifest = Get-FileHash -LiteralPath (Join-Path $env:PSEUDOCRAFT_LEGAL_ACCEPTANCE_INPUT 'manifest.json') -Algorithm SHA256
$target = 'x86_64-pc-windows-msvc'
$entry = Join-Path $Source 'apps/desktop/src-tauri/src/experimental/nemo_engine.rs'
$rustOverlay = Join-Path $Source 'benchmarks/legal-fr-acceptance-v2/native_acceptance.rs'
try {
    & python -B (Join-Path $suite '../legal-fr-acceptance/prepare-native-assets.py') --source $Source --output (Join-Path $root 'assets')
    $env:PSEUDOCRAFT_NEMO_TEST_GRAPH_DIR = Join-Path $root 'assets/gliner2'
    $env:PSEUDOCRAFT_NEMO_TEST_ORT_DLL = Join-Path $root 'assets/ort/onnxruntime.dll'
    $env:PSEUDOCRAFT_LEGAL_ACCEPTANCE_GLINER_DIR = Join-Path $root 'assets/gliner1'

    # Only the test target sees the overlay. The pinned app is never rebuilt with
    # a modified production path. Remove the overlay even on an assertion failure.
    New-Item -ItemType Directory -Force -Path (Split-Path -Parent $rustOverlay) | Out-Null
    Copy-Item -LiteralPath (Join-Path $suite 'native_acceptance.rs') -Destination $rustOverlay
    Add-Content -LiteralPath $entry -Encoding utf8 -Value @'

#[cfg(all(test, windows, feature = "s2-portable"))]
mod product_acceptance {
    use super::*;
    include!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../../benchmarks/legal-fr-acceptance-v2/native_acceptance.rs"));
}
'@
    Push-Location $Source
    try {
        rustup toolchain install "1.95.0-$target" --profile minimal --component clippy
        $env:RUSTUP_TOOLCHAIN = "1.95.0-$target"
        $env:LIBCLANG_PATH = 'C:\Program Files\LLVM\bin'
        $vc = & ./scripts/select-windows-build-tools.ps1
        $env:CMAKE_GENERATOR = 'Ninja'
        $env:CMAKE_C_COMPILER = $vc.Compiler.Replace('\', '/')
        $env:CMAKE_CXX_COMPILER = $env:CMAKE_C_COMPILER
        $env:CMAKE_LINKER = $vc.Linker.Replace('\', '/')
        $env:CARGO_TARGET_X86_64_PC_WINDOWS_MSVC_LINKER = $vc.Linker
        npm --prefix apps/desktop ci
        npm --prefix apps/desktop run build
        cargo clippy --locked --release -p anonymapp --all-targets --features s2-portable --target $target -- -D warnings

        $failed = 0
        $profiles = if ($Revision -eq 'develop') { @('m8','s0','s2') } else { @('s2') }
        foreach ($profile in $profiles) {
            $id = if ($Revision -eq 'candidate') { 's2-candidate' } elseif ($profile -eq 's2') { 's2-develop' } else { $profile }
            $env:PSEUDOCRAFT_LEGAL_ACCEPTANCE_PROFILE = $profile
            $env:PSEUDOCRAFT_LEGAL_ACCEPTANCE_OUTPUT = Join-Path $ReportDirectory "$id.json"
            $env:PSEUDOCRAFT_LEGAL_ACCEPTANCE_GIT_SHA = $sha
            [ordered]@{
                name=$id; engine_sha=$sha; corpus_manifest_sha256=$corpusManifest.Hash.ToLowerInvariant()
                profile=$profile; cpu_only=$true; qwen=$false; corpus_version=2
            } | ConvertTo-Json | Set-Content -LiteralPath (Join-Path $ReportDirectory "$id.provenance.json") -Encoding utf8
            $PSNativeCommandUseErrorActionPreference = $false
            $result = & cargo test --locked --release -p anonymapp --bin pseudocraft --features s2-portable --target $target experimental::nemo_engine::product_acceptance::legal_product_acceptance -- --ignored --exact --nocapture 2>&1
            $code = $LASTEXITCODE
            $PSNativeCommandUseErrorActionPreference = $true
            $result | ForEach-Object { Write-Host "$_" }
            $log = $result | Out-String
            $present = Test-Path -LiteralPath $env:PSEUDOCRAFT_LEGAL_ACCEPTANCE_OUTPUT -PathType Leaf
            $valid = $false
            if ($present) {
                try {
                    $report = Get-Content -Raw -LiteralPath $env:PSEUDOCRAFT_LEGAL_ACCEPTANCE_OUTPUT | ConvertFrom-Json -AsHashtable
                    $docs = @($report.documents)
                    $expected = @(1..6 | ForEach-Object { 'ACC-{0:00}' -f $_ })
                    $actual = @($docs | ForEach-Object { $_.id } | Sort-Object)
                    $statuses = @('completed','product_blocked')
                    $bad = @($docs | Where-Object {
                        $_.execution_status -cnotin $statuses -or
                        $_.completed -isnot [bool] -or
                        $_.exported -isnot [bool] -or
                        $_.restored_exact -isnot [bool] -or
                        $_.completed -ne ($_.execution_status -ceq 'completed') -or
                        ($_.completed -and (!$_.exported -or !$_.restored_exact)) -or
                        ($_.execution_status -ceq 'product_blocked' -and (!$_.failed_stage -or !$_.failure_kind))
                    })
                    $valid = $report.version -eq 2 -and $report.execution_contract -eq 1 -and
                        $report.git_sha -ceq $sha -and $report.profile -ceq $profile -and
                        $report.execution_complete -is [bool] -and $report.execution_complete -and
                        $report.all_documents_completed -is [bool] -and
                        $report.all_documents_completed -eq (@($docs | Where-Object { !$_.completed }).Count -eq 0) -and
                        $docs.Count -eq 6 -and ($actual -join ',') -ceq ($expected -join ',') -and !$bad.Count
                } catch {
                    # Keep diagnostics aggregate. A malformed report is never interpreted as an observed product result.
                    $valid = $false
                }
            }
            if (!$valid -or $code -ne 0 -or $log -notmatch 'test result: ok\. 1 passed; 0 failed') {
                $failed += 1
                Write-Host "Native execution incomplete for $id."
            } else {
                $blocks = @($docs | Where-Object { $_.execution_status -ceq 'product_blocked' }).Count
                Write-Host "Native execution complete for $id; product blocks: $blocks. Independent acceptance verdict remains required."
            }
        }
        if ($Revision -ceq 'candidate') {
            # No exception and no native guard change. Only the exact synthetic
            # critical-omission result constitutes a completed product block.
            $reg04 = [ordered]@{
                git_sha=$sha; execution_contract=1; execution_status='infrastructure_error'
                passed=$false; failure_kind='missing_or_unclassified_reg04_evidence'
            }
            try {
                $env:PSEUDOCRAFT_S2_TEST_CORPUS = Join-Path $root 'reg04'
                python -B scripts/prepare-s2-reg04.py $env:PSEUDOCRAFT_S2_TEST_CORPUS
                $PSNativeCommandUseErrorActionPreference = $false
                try {
                    $result = & cargo test --locked --release -p anonymapp --bin pseudocraft --features s2-portable --target $target experimental::nemo_engine::tests::s2_portable_known_critical_regression_reg04 -- --ignored --exact 2>&1
                    $code = $LASTEXITCODE
                } finally { $PSNativeCommandUseErrorActionPreference = $true }
                $result | ForEach-Object { Write-Host "$_" }
                $log = $result | Out-String
                if ($code -eq 0 -and $log -match 'test result: ok\. 1 passed; 0 failed') {
                    $reg04.execution_status = 'completed'
                    $reg04.passed = $true
                    $reg04.failure_kind = $null
                } elseif ($code -eq 101 -and $log -match 'test result: FAILED\. 0 passed; 1 failed' -and
                    $log -match '(?m)^known critical REG-04 omission in the S2 export\s*$') {
                    $reg04.execution_status = 'product_blocked'
                    $reg04.failure_kind = 'reg04_critical_omission'
                }
            } finally {
                $reg04 | ConvertTo-Json | Set-Content -LiteralPath (Join-Path $ReportDirectory 'reg04.json') -Encoding utf8
            }
            if ($reg04.execution_status -ceq 'infrastructure_error') { $failed += 1 }
        }
        if ($failed) { throw "$failed native executions or frozen witnesses incomplete; inspect logs and structured reports." }
    } finally { Pop-Location }
} finally {
    git -C $Source restore --worktree -- apps/desktop/src-tauri/src/experimental/nemo_engine.rs
    Remove-Item -LiteralPath $rustOverlay -Force -ErrorAction SilentlyContinue
    Remove-Item -LiteralPath $root -Recurse -Force -ErrorAction SilentlyContinue
}
