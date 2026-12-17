param(
    [Parameter(Mandatory)][string]$Application,
    [Parameter(Mandatory)][string]$CorpusDirectory,
    [Parameter(Mandatory)][string]$ReportDirectory
)
Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'
if (!$IsWindows -or $env:GITHUB_ACTIONS -cne 'true' -or
    $env:RUNNER_ENVIRONMENT -cne 'github-hosted' -or !$env:RUNNER_TEMP -or
    $env:GITHUB_SHA -cnotmatch '^[0-9a-f]{40}$') {
    throw 'Dense acceptance runs only for an exact executable revision on an isolated hosted Windows runner.'
}
$applicationItem = Get-Item -LiteralPath $Application
if ($applicationItem.PSIsContainer -or ($applicationItem.Attributes -band [IO.FileAttributes]::ReparsePoint) -ne 0) {
    throw 'The verified portable executable must be a regular file.'
}
$app = $applicationItem.FullName
$corpus = (Get-Item -LiteralPath $CorpusDirectory).FullName
$report = [IO.Path]::GetFullPath($ReportDirectory)
New-Item -ItemType Directory -Force -Path $report | Out-Null
$case = 'legal-acceptance-v2-acc02-webview.json'
$proof = Join-Path $report $case
if (Test-Path -LiteralPath $proof) { throw 'Refusing to overwrite an existing WebView2 qualification report.' }

$work = Join-Path $env:RUNNER_TEMP ('pseudocraft-legal-v2-' + [Guid]::NewGuid().ToString('N'))
$python = (Get-Command python.exe).Source
$complete = $false
try {
    & $python -B (Join-Path $PSScriptRoot 'stage_webview.py') --corpus $corpus --out $work
    if ($LASTEXITCODE -ne 0) { throw 'Dense acceptance probe staging failed.' }
    Push-Location $work
    try {
        # The existing probe is responsible for a cold cache, the disposable
        # standard user, signed EdgeDriver, the per-app outbound block and its
        # cleanup. The dense application run occurs only after offline restart.
        ./scripts/windows-model-cache-e2e/run-ci.ps1 -Application $app -NemoEval -Backend cpu -S2 `
            -LegalAcceptanceFixture (Join-Path $work 'fixture/ACC-02.txt')
        if (!(Test-Path -LiteralPath (Join-Path $work "target/$case") -PathType Leaf)) {
            throw 'The dense native probe did not produce its qualification report.'
        }
        $status = Get-Content -LiteralPath (Join-Path $work "target/$case") -Raw | ConvertFrom-Json
        if ($status.schema -ne 1 -or $status.document -cne 'ACC-02' -or
            $status.scenario -cne 's2_offline_native_webview2_dense_v2' -or
            $status.verdict -cnotin @('pass','product_failure') -or
            ($status.verdict -ceq 'pass' -and (!$status.passed -or $status.stage -cne 'complete' -or
            !$status.restoration_exact -or !$status.export_written)) -or
            ($status.verdict -ceq 'product_failure' -and $status.passed)) {
            throw 'Dense native acceptance did not return a measured product verdict.'
        }
        $complete = $true
    } finally { Pop-Location }
} finally {
    try {
        $observed = Join-Path $work "target/$case"
        if (Test-Path -LiteralPath $observed -PathType Leaf) {
            $aggregate = Get-Content -LiteralPath $observed -Raw | ConvertFrom-Json -AsHashtable
            $aggregate.candidate_sha = $env:GITHUB_SHA
            $aggregate.application_sha256 = (Get-FileHash -LiteralPath $app -Algorithm SHA256).Hash.ToLowerInvariant()
            if (!$complete) {
                $aggregate.verdict = 'infrastructure_failure'
                $aggregate.failure_reason = 'native_probe_not_completed'
            }
            $aggregate.passed = $complete -and $aggregate.verdict -ceq 'pass'
        } else {
            $aggregate = @{schema = 1; document = 'ACC-02'; stage = 'native_probe_not_completed'; passed = $false;
                           verdict = 'infrastructure_failure'; failure_reason = 'native_probe_not_completed';
                           candidate_sha = $env:GITHUB_SHA}
        }
        $aggregate | ConvertTo-Json -Depth 5 | Set-Content -LiteralPath $proof -Encoding utf8NoBOM
    } finally {
        if (Test-Path -LiteralPath $work -PathType Container) {
            Remove-Item -Recurse -Force -LiteralPath $work
        }
    }
}
