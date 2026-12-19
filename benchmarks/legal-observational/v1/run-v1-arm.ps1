param(
    [Parameter(Mandatory)][string]$Source,
    [Parameter(Mandatory)][string]$Suite,
    [Parameter(Mandatory)][ValidateSet('base','head')][string]$Role,
    [Parameter(Mandatory)][string]$Output,
    [switch]$WithRust,
    [switch]$WithDpapi
)
Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'
if (!$IsWindows -or $env:GITHUB_ACTIONS -cne 'true' -or
    $env:RUNNER_ENVIRONMENT -cne 'github-hosted' -or !$env:RUNNER_TEMP) {
    throw 'Windows observation requires ephemeral GitHub-hosted desktop'
}
$expected = @{
    base = 'ff0e9c078e79e58de6bb948bbc65be653e265c32'
    head = '39bdf03d1e745a90f789107938557c97590457b4'
}
$sha = $expected[$Role]
$trusted = '39bdf03d1e745a90f789107938557c97590457b4'
$Source = (Resolve-Path -LiteralPath $Source).Path
$Suite = (Resolve-Path -LiteralPath $Suite).Path
if ($Source -ceq $Suite) { throw 'Trusted suite must have its own checkout' }
if ((git -C $Source rev-parse HEAD) -cne $sha -or (git -C $Suite rev-parse HEAD) -cne $trusted -or
    (git -C $Source status --porcelain --untracked-files=no) -or
    (git -C $Suite status --porcelain --untracked-files=no)) { throw 'Expected exact clean source and suite pins' }
$Output = [IO.Path]::GetFullPath($Output)
New-Item -ItemType Directory -Path $Output | Out-Null
$runnerTemp = $env:RUNNER_TEMP
$original = @{ runner = $env:RUNNER_TEMP; cargo = $env:CARGO_TARGET_DIR; sha = $env:GITHUB_SHA }
$env:RUNNER_TEMP = (New-Item -ItemType Directory -Path (Join-Path $runnerTemp ('paired-v1-' + $Role + '-' + [Guid]::NewGuid().ToString('N')))).FullName
$env:CARGO_TARGET_DIR = Join-Path $env:RUNNER_TEMP 'target'
$env:GITHUB_SHA = $sha
$env:LIBCLANG_PATH = 'C:\Program Files\LLVM\bin'
$r = [ordered]@{
    scope='v1_absolute_probe_observation_only'; role=$Role; engine_sha=$sha
    source_tree=(git -C $Source rev-parse 'HEAD^{tree}'); evaluator_sha=$trusted
    rust='not_attempted'; portable='not_attempted'; webview='not_attempted'
    dpapi_workspace_restart='unknown'; dpapi_webview_restart='unknown'; comparable_v2_occurrence_receipt=$false
}
$overlayTouched=@()
Push-Location $Source
try {
    if ($WithRust) {
        # The frozen runner's 'develop' switch selects legacy 1aeb675, not
        # exact PR base. Its 'candidate' switch pins each arm independently.
        & pwsh -NoProfile -File (Join-Path $Suite 'benchmarks/legal-fr-acceptance/run-native-ci.ps1') -Source $Source -Revision candidate -CandidateSha $sha -ReportDirectory (Join-Path $Output 'rust-legacy-aggregates')
        $r.rust = if ($LASTEXITCODE -eq 0) { 'runner_completed' } else { 'runner_nonzero_read_structured_artifacts' }
    }
    if ($WithDpapi) {
        # Existing exact same Rust test name on both arms. One success is
        # required; zero tests matched is unknown, never pass.
        $test = 'historical_markdown_replays_pending_recategorization_and_mapping_after_restart'
        $list = & cargo test --locked --release -p anonymapp --features s2-portable --target x86_64-pc-windows-msvc $test -- --list 2>&1
        if ($LASTEXITCODE -eq 0 -and @($list | Where-Object { "$_" -match ("(^|::)" + $test + ': test$') }).Count -eq 1) {
            $lines = & cargo test --locked --release -p anonymapp --features s2-portable --target x86_64-pc-windows-msvc $test -- --nocapture 2>&1
            $code=$LASTEXITCODE
            $r.dpapi_workspace_restart=if ($code -eq 0 -and ($lines | Out-String) -match '1 passed; 0 failed') {
                'pass_rust_workspace_only'
            } else { 'unknown_or_failed_rust_workspace' }
        }
    }
    & pwsh -NoProfile -File './scripts/build-portable-windows.ps1' -Backend cpu -S2 -PythonExe (Get-Command python.exe).Source
    if ($LASTEXITCODE -ne 0 -or !(Test-Path -LiteralPath 'target/PseudoCraft-Windows-x64-Portable-DEV.zip')) {
        $r.portable='build_failed'
        return
    }
    & pwsh -NoProfile -File './scripts/test-portable-eval-windows.ps1' -Backend cpu
    if ($LASTEXITCODE -ne 0) { $r.portable='portable_validation_failed'; return }
    $app = Join-Path $env:RUNNER_TEMP 'pseudocraft-eval-smoke/_application/PseudoCraft-TXT-EXPERIMENTAL.exe'
    if (!(Test-Path -LiteralPath $app -PathType Leaf)) { $r.portable='verified_app_missing'; return }
    $r.portable='verified'
    $r.binary_sha256=(Get-FileHash -LiteralPath $app).Hash.ToLowerInvariant()
    $corpus = Join-Path $env:RUNNER_TEMP 'acceptance-corpus'
    & python -B (Join-Path $Suite 'benchmarks/legal-fr-acceptance/corpus.py') build --out $corpus
    if ($LASTEXITCODE -ne 0) { $r.webview='trusted_corpus_build_failed'; return }
    $r.corpus_manifest_sha256=(Get-FileHash -LiteralPath (Join-Path $corpus 'manifest.json')).Hash.ToLowerInvariant()
    $probe = @(
        'scripts/windows-model-cache-e2e/run-ci.ps1',
        'scripts/windows-model-cache-e2e/run.py',
        'scripts/windows-webview-e2e/native-dialog.ps1',
        'scripts/windows-legal-acceptance/run.py'
    )
    $r.probe_sha256=[ordered]@{}
    foreach ($path in $probe) {
        New-Item -ItemType Directory -Force -Path (Split-Path -Parent $path) | Out-Null
        $reference=Join-Path $Suite $path
        git ls-files --error-unmatch -- $path 2>$null | Out-Null
        $isTracked=$LASTEXITCODE -eq 0
        if (!$isTracked -and (Test-Path -LiteralPath $path)) { throw 'Refusing to overwrite pre-existing untracked file' }
        $overlayTouched += @{path=$path; tracked=$isTracked}
        Copy-Item -LiteralPath $reference -Destination $path -Force
        $r.probe_sha256[$path]=(Get-FileHash -LiteralPath $reference).Hash.ToLowerInvariant()
    }
    $receipt='target/legal-acceptance-webview.json'
    if (Test-Path -LiteralPath $receipt) { throw 'Unexpected stale native V1 receipt' }
    & pwsh -NoProfile -File './scripts/windows-model-cache-e2e/run-ci.ps1' -Application $app -NemoEval -Backend cpu -S2 -LegalAcceptanceFixture (Join-Path $corpus 'ACC-01.txt')
    $r.webview=if ($LASTEXITCODE -eq 0) { 'runner_completed' } else { 'runner_nonzero_read_structured_artifacts' }
    if (Test-Path -LiteralPath $receipt -PathType Leaf) {
        Copy-Item -LiteralPath $receipt -Destination (Join-Path $Output 'v1-webview-aggregate.json')
        $r.webview_receipt_sha256=(Get-FileHash -LiteralPath $receipt).Hash.ToLowerInvariant()
    }
} finally {
    foreach ($entry in $overlayTouched) {
        if ($entry.tracked) {
            git restore --source=$sha --worktree -- $entry.path
            if ($LASTEXITCODE -ne 0) { $r.webview='overlay_cleanup_failed' }
        } elseif (Test-Path -LiteralPath $entry.path) {
            Remove-Item -LiteralPath $entry.path
        }
    }
    $r | ConvertTo-Json -Depth 6 | Set-Content -LiteralPath (Join-Path $Output 'v1-observation.json') -Encoding utf8NoBOM
    Pop-Location
    $env:RUNNER_TEMP=$original.runner
    $env:CARGO_TARGET_DIR=$original.cargo
    $env:GITHUB_SHA=$original.sha
}
