param(
    [Parameter(Mandatory)]
    [ValidateSet('Prepare', 'Run')]
    [string] $Mode
)
$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest
$root = (Get-Item (Join-Path $PSScriptRoot '..')).FullName
$base = Join-Path $env:RUNNER_TEMP 'm7-reference'
$reports = Join-Path $env:RUNNER_TEMP 'm7-reports'
$assets = Join-Path $env:RUNNER_TEMP 'm7-assets'
$utf8 = [Text.UTF8Encoding]::new($false)
$rust = '+1.95.0-x86_64-pc-windows-msvc'

function Assert-Hash([string] $File, [string] $Expected) {
    if ($Expected -notmatch '^[a-fA-F0-9]{64}$' -or
        !(Test-Path -LiteralPath $File -PathType Leaf) -or
        (Get-FileHash -LiteralPath $File -Algorithm SHA256).Hash -ne $Expected) {
        throw "SHA-256 mismatch: $([IO.Path]::GetFileName($File))"
    }
}

# Cache by exact model and runtime manifest identities, independently per tree.
function Get-AssetKey([string] $Tree) {
    $material = foreach ($file in 'tools/m3b/model-release.json', 'tools/m2/local-model.sha256', 'tools/m2/runtime-assets.json') {
        [IO.File]::ReadAllText((Join-Path $Tree $file)).Replace(([string][char]13 + [char]10), [string][char]10)
    }
    $bytes = $utf8.GetBytes(($material -join [char]10))
    [Convert]::ToHexString([Security.Cryptography.SHA256]::HashData($bytes)).ToLowerInvariant()
}

function Install-BenchmarkAssets([string] $Tree) {
    $key = Get-AssetKey $Tree
    $dir = Join-Path $assets $key
    $model = Join-Path $dir 'model'
    $ort = Join-Path $dir 'ort'
    $modelPins = @(Get-Content -LiteralPath (Join-Path $Tree 'tools/m2/local-model.sha256'))
    $runtimePin = (Get-Content -LiteralPath (Join-Path $Tree 'tools/m2/runtime-assets.json') -Raw | ConvertFrom-Json -AsHashtable).windows
    New-Item -ItemType Directory -Force -Path $dir | Out-Null
    if (!(Test-Path -LiteralPath (Join-Path $model 'model.onnx') -PathType Leaf)) {
        $download = Join-Path $env:RUNNER_TEMP ('m7-download-' + $key)
        $pin = Get-Content -LiteralPath (Join-Path $Tree 'tools/m3b/model-release.json') -Raw | ConvertFrom-Json
        if ($pin.file -notmatch '^[a-zA-Z0-9._-]+\.zip$') { throw 'Invalid model asset name.' }
        python (Join-Path $Tree 'tools/m3b/prepare-offline-models.py') $download gliner | Out-Host
        if ($LASTEXITCODE -ne 0) { throw 'Pinned GLiNER download failed.' }
        $zip = Join-Path (Join-Path $download 'gliner') $pin.file
        Assert-Hash $zip $pin.sha256
        Expand-Archive -LiteralPath $zip -DestinationPath $model -Force
        Remove-Item -LiteralPath $zip
    }
    if ($modelPins.Count -lt 2) { throw 'Incomplete model manifest.' }
    foreach ($line in $modelPins) {
        if ($line -notmatch '^([a-fA-F0-9]{64})\s+([a-zA-Z0-9][a-zA-Z0-9._-]*)$') { throw 'Invalid model manifest.' }
        Assert-Hash (Join-Path $model $Matches[2]) $Matches[1]
    }
    if (!(Test-Path -LiteralPath (Join-Path $ort 'onnxruntime.dll') -PathType Leaf)) {
        if ($runtimePin.url -notmatch '^https://files\.pythonhosted\.org/packages/[a-zA-Z0-9/._-]+\.whl$') { throw 'Invalid ONNX Runtime source.' }
        $zip = Join-Path $env:RUNNER_TEMP ('m7-ort-' + $key + '.zip')
        $temp = Join-Path $env:RUNNER_TEMP ('m7-ort-expanded-' + $key)
        curl.exe -q --location --fail --silent --show-error --retry 2 --max-time 180 --proto '=https' --proto-redir '=https' --output $zip $runtimePin.url
        if ($LASTEXITCODE -ne 0) { throw 'Pinned ONNX Runtime download failed.' }
        Assert-Hash $zip $runtimePin.archive_sha256
        Expand-Archive -LiteralPath $zip -DestinationPath $temp -Force
        New-Item -ItemType Directory -Path $ort -Force | Out-Null
        foreach ($entry in $runtimePin.files.GetEnumerator()) {
            if ($entry.Key -notmatch '^onnxruntime/(?:capi/)?[a-zA-Z0-9._-]+$') { throw 'Invalid runtime asset name.' }
            $file = Join-Path $temp $entry.Key
            Assert-Hash $file $entry.Value
            Copy-Item -LiteralPath $file -Destination $ort
        }
        Remove-Item -LiteralPath $zip
        Remove-Item -LiteralPath $temp -Recurse
    }
    foreach ($entry in $runtimePin.files.GetEnumerator()) {
        Assert-Hash (Join-Path $ort (Split-Path -Leaf $entry.Key)) $entry.Value
    }
    @{ Model = $model; Runtime = (Join-Path $ort 'onnxruntime.dll') }
}

if ($Mode -eq 'Prepare') {
    $actual = git -C $root rev-parse HEAD
    if ($LASTEXITCODE -ne 0 -or $actual -ne $env:CANDIDATE_SHA) { throw 'Unexpected candidate revision.' }
    $reference = $env:REFERENCE_SHA
    if ([string]::IsNullOrWhiteSpace($reference)) {
        $reference = git -C $root rev-parse HEAD^1
        if ($LASTEXITCODE -ne 0) { throw 'First-parent reference unavailable.' }
    }
    if ($reference -notmatch '^[a-fA-F0-9]{40}$') { throw 'Expected an exact 40-character reference SHA.' }
    git -C $root worktree add --detach $base $reference
    if ($LASTEXITCODE -ne 0) { throw 'Cannot materialize exact reference SHA.' }
    $keyA = Get-AssetKey $root
    $keyB = Get-AssetKey $base
    "assets_key=$keyA-$keyB" >> $env:GITHUB_OUTPUT
    return
}

if ($env:BENCH_PROFILE -notin 'smoke', 'regression', 'full') { throw 'GitHub Actions only runs the public profiles.' }
New-Item -ItemType Directory -Force -Path $reports | Out-Null
$harness = 'crates/anonym-core/examples/m7_qualification'
$harnessBase = Join-Path $base $harness
$harnessHead = Join-Path $root $harness
$caseDir = Join-Path $base 'benchmarks/m7'
$evalTree = $base
if (!(Test-Path -LiteralPath (Join-Path $harnessBase 'main.rs') -PathType Leaf)) {
    if ((Test-Path -LiteralPath $harnessBase) -or (Test-Path -LiteralPath $caseDir)) {
        throw 'Incomplete reference evaluator; refusing an implicit bootstrap.'
    }
    # The first M7 PR has no evaluator on its base yet.
    $evalTree = $root
    $caseDir = Join-Path $root 'benchmarks/m7'
    Copy-Item -LiteralPath $harnessHead -Destination $harnessBase -Recurse
} else {
    # Score both engines against the frozen reference evaluator, not new labels
    # or scoring changes proposed by the candidate. Keep patches out of Git.
    if (Test-Path -LiteralPath $harnessHead) { Remove-Item -LiteralPath $harnessHead -Recurse -Force }
    Copy-Item -LiteralPath $harnessBase -Destination $harnessHead -Recurse
}
$corpus = Join-Path $env:RUNNER_TEMP 'm7-public-corpus.json'
# Normalize checkout line endings only; the manifest pins the exact UTF-8 bytes used.
[IO.File]::WriteAllText($corpus, [IO.File]::ReadAllText((Join-Path $caseDir 'corpus.json')).Replace(([string][char]13 + [char]10), [string][char]10), $utf8)
$manifest = (Get-Content -LiteralPath (Join-Path $caseDir 'corpus.sha256') -Raw).Trim()
if ($manifest -notmatch '^([a-fA-F0-9]{64})(?:[ \t]+(?:\*?benchmarks/m7/)?corpus\.json)?$') { throw 'Invalid corpus manifest.' }
$env:PSEUDOCRAFT_BENCH_CORPUS_PIN = $Matches[1]
Assert-Hash $corpus $env:PSEUDOCRAFT_BENCH_CORPUS_PIN
$env:PSEUDOCRAFT_BENCH_EVALUATOR = git -C $evalTree rev-parse HEAD
if ($LASTEXITCODE -ne 0) { throw 'Cannot identify benchmark evaluator revision.' }
("Evaluator: " + $env:PSEUDOCRAFT_BENCH_EVALUATOR + "; Corpus SHA-256: " + $env:PSEUDOCRAFT_BENCH_CORPUS_PIN) |
    Add-Content -LiteralPath $env:GITHUB_STEP_SUMMARY
$basePins = Install-BenchmarkAssets $base
$headPins = Install-BenchmarkAssets $root
$cpu = (Get-CimInstance Win32_Processor | Select-Object -First 1).Name
$machine = Get-CimInstance Win32_ComputerSystem
$env:PSEUDOCRAFT_BENCH_HOST = "$cpu; $($machine.NumberOfLogicalProcessors) logical CPUs; $($machine.TotalPhysicalMemory) bytes RAM; $($env:ImageOS)/$($env:ImageVersion)"
("Runner: " + $env:PSEUDOCRAFT_BENCH_HOST) | Add-Content -LiteralPath $env:GITHUB_STEP_SUMMARY
("Candidate: " + $env:CANDIDATE_SHA + "; reference: " + (git -C $base rev-parse HEAD)) | Add-Content -LiteralPath $env:GITHUB_STEP_SUMMARY

function Invoke-Measurement([string] $Tree, [string] $Name, [hashtable] $Pins, [string] $CorpusFile, [string] $Profile, [string] $Tag = "") {
    Push-Location -LiteralPath $Tree
    try {
        $env:CARGO_TARGET_DIR = Join-Path $env:RUNNER_TEMP ('m7-target-' + $Name)
        $env:PSEUDOCRAFT_BENCH_REVISION = git rev-parse HEAD
        if ($LASTEXITCODE -ne 0) { throw 'Cannot identify engine revision.' }
        cargo $rust build --release --locked -p anonym-core --features native --example m7_qualification
        if ($LASTEXITCODE -ne 0) { throw "M7 benchmark compilation failed ($Name)." }
        $info = [Diagnostics.ProcessStartInfo]::new()
        $info.FileName = Join-Path $env:CARGO_TARGET_DIR 'release/examples/m7_qualification.exe'
        $info.UseShellExecute = $false
        $reportName = $Tag + $Name
        foreach ($arg in 'run', $Profile, $CorpusFile, $Pins.Model, $Pins.Runtime, (Join-Path $reports "$reportName.json"), (Join-Path $reports "$reportName.md")) {
            $info.ArgumentList.Add($arg)
        }
        $clock = [Diagnostics.Stopwatch]::StartNew()
        $child = [Diagnostics.Process]::Start($info)
        $peak = $null
        $cpuMs = $null
        try {
            do {
                try {
                    $child.Refresh()
                    $peak = [Math]::Max([long] $peak, $child.PeakWorkingSet64)
                    $cpuMs = $child.TotalProcessorTime.TotalMilliseconds
                } catch [InvalidOperationException] {
                    # It can exit between testing and reading the counters.
                } catch [ComponentModel.Win32Exception] {
                    # Missing counters are not an engine failure.
                }
            } until ($child.WaitForExit(100))
            try { $cpuMs = $child.TotalProcessorTime.TotalMilliseconds } catch [InvalidOperationException] { } catch [ComponentModel.Win32Exception] { }
            $clock.Stop()
            $numbers = [ordered]@{
                revision = $env:PSEUDOCRAFT_BENCH_REVISION
                wall_ms = $clock.Elapsed.TotalMilliseconds
                cpu_ms = $cpuMs
                peak_working_set_bytes = $peak
                sampling_interval_ms = 100
            }
            $numbers | ConvertTo-Json | Set-Content -LiteralPath (Join-Path $reports "$reportName-resources.json")
            "Processus $($reportName): $($numbers.wall_ms) ms réelles, CPU $cpuMs ms, pic observé $peak octets (vide si indisponible)." |
                Add-Content -LiteralPath $env:GITHUB_STEP_SUMMARY
            if ($child.ExitCode -ne 0) { throw "M7 measurement failed ($Name)." }
        } finally { $child.Dispose() }
    } finally { Pop-Location }
}

function Compare-Reports([string] $Tag = "") {
    Push-Location -LiteralPath $root
    try {
        $bench = Join-Path (Join-Path $env:RUNNER_TEMP 'm7-target-candidate') 'release/examples/m7_qualification.exe'
        & $bench compare (Join-Path $reports "${Tag}baseline.json") (Join-Path $reports "${Tag}candidate.json") (Join-Path $reports "${Tag}comparison.json") (Join-Path $reports "${Tag}comparison.md")
        if ($LASTEXITCODE -ne 0) { throw "Non-regression comparison failed: $Tag" }
    } finally { Pop-Location }
}

Invoke-Measurement $base baseline $basePins $corpus $env:BENCH_PROFILE
Invoke-Measurement $root candidate $headPins $corpus $env:BENCH_PROFILE
Compare-Reports

# M7.2 is qualified against immutable public synthetic holdouts with both
# engines. No user-provided paths and no change to the strict gate.
$holdouts = [ordered]@{
    'm71-v1' = @('critical/holdout.json', '9e72e4fc627656e2646571ccd326c068e67386adda85bfce6cbb3c20561526e8')
    'm71-v2' = @('critical/blind-v2/holdout.json', '617eb612953fb50e49896476c8d93d18436237ed94c3315ca1d3e2cc783a5d4f')
    'm72-v1' = @('m72/blind-v1/holdout.json', '91d5b35ffc1c93255a777933db3bc841807e6c3a6a8b9a2350752b654f29fee9')
}
foreach ($entry in $holdouts.GetEnumerator()) {
    $sourceTree = if ($entry.Key -eq 'm72-v1') { $root } else { $base }
    $source = Join-Path $sourceTree ('benchmarks/m7/' + $entry.Value[0])
    $holdoutFile = Join-Path $env:RUNNER_TEMP ("m7-holdout-$($entry.Key).json")
    [IO.File]::WriteAllText($holdoutFile, [IO.File]::ReadAllText($source).Replace(([string][char]13 + [char]10), [string][char]10), $utf8)
    $env:PSEUDOCRAFT_BENCH_CORPUS_PIN = $entry.Value[1]
    Assert-Hash $holdoutFile $env:PSEUDOCRAFT_BENCH_CORPUS_PIN
    $tag = "holdout-$($entry.Key)-"
    Invoke-Measurement $base baseline $basePins $holdoutFile 'full' $tag
    Invoke-Measurement $root candidate $headPins $holdoutFile 'full' $tag
}
$env:PSEUDOCRAFT_BENCH_CORPUS_PIN = (Get-FileHash -LiteralPath $corpus -Algorithm SHA256).Hash.ToLowerInvariant()

if ($env:BENCH_EXTERNAL -notin 'off', 'pr', 'full') { throw 'Unknown public campaign profile.' }
if ($env:BENCH_EXTERNAL -ne 'off') {
    # Never accept a user-supplied path or URL in Actions. Use the reviewed
    # manifest from the reference, or bootstrap on the PR introducing it.
    $externalDir = Join-Path $base 'benchmarks/m7'
    if (!(Test-Path -LiteralPath (Join-Path $externalDir 'external_corpora.py') -PathType Leaf)) {
        $externalDir = Join-Path $root 'benchmarks/m7'
    }
    $externalCorpus = Join-Path $env:RUNNER_TEMP 'm7-external-public.json'
    $sourceCache = Join-Path $env:RUNNER_TEMP 'm7-datasets'
    $datasets = @('gretel-fr-finance', 'fr-pii-bench')
    if ($env:BENCH_EXTERNAL -eq 'full') { $datasets += 'openpii-fr' }
    python -m pip install --disable-pip-version-check 'pyarrow==26.0.1'
    if ($LASTEXITCODE -ne 0) { throw 'Cannot provision public corpus adapter.' }
    python (Join-Path $externalDir 'external_corpora.py') --datasets @datasets --cache $sourceCache --fetch --profile $env:BENCH_EXTERNAL --output $externalCorpus --stats (Join-Path $reports 'external-corpus-stats.json')
    if ($LASTEXITCODE -ne 0) { throw 'Cannot verify or prepare external public corpora.' }
    try {
        Push-Location -LiteralPath $root
        try {
            $env:CARGO_TARGET_DIR = Join-Path $env:RUNNER_TEMP 'm7-target-candidate'
            cargo $rust run --release --locked -p anonym-core --features native --example m7_nir_trace -- (Join-Path $sourceCache 'fr-pii-bench.jsonl') |
                Set-Content -Encoding utf8 -LiteralPath (Join-Path $reports 'external-nir-rule-trace.json')
            if ($LASTEXITCODE -ne 0) { throw 'Pinned NIR rule qualification could not run.' }
        } finally { Pop-Location }
        Invoke-Measurement $base baseline $basePins $externalCorpus 'full' 'external-'
        Invoke-Measurement $root candidate $headPins $externalCorpus 'full' 'external-'
        Compare-Reports 'external-'
        python (Join-Path $root 'benchmarks/m7/residual_impact.py') --report (Join-Path $reports 'external-candidate.json') --metadata (Join-Path $reports 'external-corpus-stats.json') --json (Join-Path $reports 'external-residual-impact.json') --markdown (Join-Path $reports 'external-residual-impact.md')
        if ($LASTEXITCODE -ne 0) { throw 'Residual impact report could not be generated.' }
    } finally {
        Remove-Item -LiteralPath $externalCorpus -Force
    }
}
