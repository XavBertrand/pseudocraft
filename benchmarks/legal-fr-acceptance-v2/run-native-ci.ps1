param(
    [Parameter(Mandatory)][string]$Source,
    [Parameter(Mandatory)][ValidateSet('develop','pr46')][string]$Revision,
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
$sha = @{ develop = '1aeb67545bd7e5f0f34f7b537db7d541a3f1343b'; pr46 = '6f69bcc4d4b572995e11433fd6a0eb474b0d14f8' }[$Revision]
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
            $id = if ($Revision -eq 'pr46') { 's2-pr46' } elseif ($profile -eq 's2') { 's2-develop' } else { $profile }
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
            $passed = $present -and $code -eq 0 -and $log -match 'test result: ok\. 1 passed; 0 failed'
            if (!$passed) {
                # Known reference failures are data, not a bypass for the candidate.
                # A crash, missing report or skipped test still breaks the infrastructure.
                $referenceProductFailure = $Revision -eq 'develop' -and $present -and $code -eq 101 -and
                    $log -match 'native acceptance pipeline incomplete: read the aggregate report'
                if ($referenceProductFailure) {
                    Write-Host "Reference $id failed functional acceptance; report retained."
                } else {
                    $failed += 1
                }
            }
        }
        if ($Revision -eq 'pr46') {
            # No exceptions: retain the frozen critical confidentiality witness.
            $env:PSEUDOCRAFT_S2_TEST_CORPUS = Join-Path $root 'reg04'
            python -B scripts/prepare-s2-reg04.py $env:PSEUDOCRAFT_S2_TEST_CORPUS
            $PSNativeCommandUseErrorActionPreference = $false
            $result = & cargo test --locked --release -p anonymapp --bin pseudocraft --features s2-portable --target $target experimental::nemo_engine::tests::s2_portable_known_critical_regression_reg04 -- --ignored --exact 2>&1
            $code = $LASTEXITCODE
            $PSNativeCommandUseErrorActionPreference = $true
            $result | ForEach-Object { Write-Host "$_" }
            if ($code -ne 0 -or ($result | Out-String) -notmatch 'test result: ok\. 1 passed; 0 failed') {
                $failed += 1
            }
        }
        if ($failed) { throw "$failed native profiles or frozen regressions failed; inspect the reports and log." }
    } finally { Pop-Location }
} finally {
    git -C $Source restore --worktree -- apps/desktop/src-tauri/src/experimental/nemo_engine.rs
    Remove-Item -LiteralPath $rustOverlay -Force -ErrorAction SilentlyContinue
    Remove-Item -LiteralPath $root -Recurse -Force -ErrorAction SilentlyContinue
}
