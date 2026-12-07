[CmdletBinding()]
param(
    [Parameter(Mandatory)] [string] $RuntimeDirectory,
    [Parameter(Mandatory)] [string] $Report
)
Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'
if (!$IsWindows -or !$env:RUNNER_TEMP) { throw 'M7 PDF expects an isolated Windows runner.' }
$root = (Get-Item (Join-Path $PSScriptRoot '..')).FullName
if (!$env:CARGO_TARGET_DIR -or !$env:PSEUDOCRAFT_PDFIUM_TEST_ASSETS -or
    $env:PSEUDOCRAFT_PDFIUM_WORKER_SHA256 -notmatch '^[a-fA-F0-9]{64}$') {
    throw 'Windows worker, worker pin, and Cargo target directory are required.'
}
$worker = Join-Path $env:PSEUDOCRAFT_PDFIUM_TEST_ASSETS 'pseudocraft-pdfium-worker.exe'
if ((Get-FileHash -LiteralPath $worker -Algorithm SHA256).Hash -ne $env:PSEUDOCRAFT_PDFIUM_WORKER_SHA256) {
    throw 'Worker SHA-256 differs from the compile-time pin.'
}

# These are the same ORT files already extracted in the Windows workflow.
$runtimePin = (Get-Content (Join-Path $root 'tools/m2/runtime-assets.json') -Raw | ConvertFrom-Json -AsHashtable).windows
foreach ($entry in $runtimePin.files.GetEnumerator()) {
    $file = Join-Path $RuntimeDirectory (Split-Path -Leaf $entry.Key)
    if ((Get-FileHash -LiteralPath $file -Algorithm SHA256).Hash -ne $entry.Value) {
        throw 'ORT asset SHA-256 differs from the release manifest.'
    }
}
$runtime = (Get-Item -LiteralPath (Join-Path $RuntimeDirectory 'onnxruntime.dll')).FullName
$work = Join-Path $env:RUNNER_TEMP ('m7-pdf-e2e-' + [Guid]::NewGuid().ToString('N'))
New-Item -ItemType Directory -Path $work | Out-Null
Push-Location $root
try {
    if (Test-Path -LiteralPath $Report) { throw 'The PDF E2E report path already exists.' }
    $fixtures = Join-Path $work 'fixtures'
    py -3 benchmarks/m7/prepare_pdf_e2e.py $fixtures
    if ($LASTEXITCODE -ne 0) { throw 'Pinned synthetic fixture staging failed.' }

    # The release helper streams, bounds and verifies every download. The
    # production loaders verify model payloads again before local inference.
    $download = Join-Path $work 'download'
    py -3 tools/m3b/prepare-offline-models.py $download gliner ocr orientation | Out-Null
    if ($LASTEXITCODE -ne 0) { throw 'Pinned PDF benchmark models failed to download.' }
    $pin = Get-Content tools/m3b/model-release.json -Raw | ConvertFrom-Json
    if ($pin.file -notmatch '^[a-zA-Z0-9._-]+\.zip$') { throw 'Invalid GLiNER asset name.' }
    $archive = Join-Path (Join-Path $download 'gliner') $pin.file
    $model = Join-Path $work 'gliner'
    Expand-Archive -LiteralPath $archive -DestinationPath $model
    Remove-Item -LiteralPath $archive
    foreach ($line in Get-Content tools/m2/local-model.sha256) {
        if ($line -notmatch '^([a-fA-F0-9]{64})\s+([a-zA-Z0-9][a-zA-Z0-9._-]*)$') {
            throw 'Invalid model checksum entry.'
        }
        $file = Join-Path $model $Matches[2]
        if ((Get-FileHash -LiteralPath $file -Algorithm SHA256).Hash -ne $Matches[1]) {
            throw 'Expanded GLiNER asset digest differs.'
        }
    }
    $ocr = Join-Path $download 'ocr'
    foreach ($asset in (Get-Content tools/m3b/ocr-model-release.json -Raw | ConvertFrom-Json).assets) {
        if ($asset.pack -notin 'ocr', 'orientation' -or $asset.file -notmatch '^[A-Za-z0-9._-]+\.onnx$') {
            throw 'Invalid OCR model manifest entry.'
        }
        if ($asset.pack -eq 'orientation') {
            Copy-Item -LiteralPath (Join-Path (Join-Path $download 'orientation') $asset.file) -Destination $ocr
        }
        if ((Get-FileHash -LiteralPath (Join-Path $ocr $asset.file) -Algorithm SHA256).Hash -ne $asset.sha256) {
            throw 'OCR asset differs from the pin.'
        }
    }

    cargo build --locked --release -p anonym-service --features ocr-preview,native-test-support --target x86_64-pc-windows-msvc --example m7_pdf_end_to_end
    if ($LASTEXITCODE -ne 0) { throw 'M7 PDF Windows probe failed to compile.' }
    $exe = Join-Path $env:CARGO_TARGET_DIR 'x86_64-pc-windows-msvc/release/examples/m7_pdf_end_to_end.exe'
    $output = & $exe (Join-Path $fixtures 'manifest.json') $env:PSEUDOCRAFT_PDFIUM_TEST_ASSETS $ocr $model $runtime
    $probeStatus = $LASTEXITCODE
    if (!$output) { throw 'M7 PDF emitted no aggregate evidence.' }

    # Rebuild a closed, whitelist-only aggregate before publishing. Any raw
    # stdout is held only in this process, never written to workflow logs.
    $data = ($output -join "`n") | ConvertFrom-Json -AsHashtable
    if ($data.schema -ne 1 -or $data.synthetic_only -ne $true -or $data.worker_pinned -ne $true -or
        $data.observable -ne 'durable_txt_export_native_dpapi' -or $data.cases.Count -ne 4) {
        throw 'M7 PDF report has an unexpected schema.'
    }
    $rows = foreach ($case in $data.cases) {
        if ($case.status -notin 'intake_refused','render_refused','ocr_review_blocked',
            'review','guard','no_substitutions','error','exported','isolated case','artifact','revision' -or
            ($case['route'] -and $case['route'] -notin 'strict_native','confined_ocr')) {
            throw 'M7 PDF encountered an unexpected status or route.'
        }
        $counts = $null
        if ($case['extraction']) {
            $counts = [ordered]@{}
            foreach ($key in 'reference_chars','character_edits','reference_words','word_edits',
                'pii_mentions','extraction_missing','original_mentions_visible_after_export',
                'extracted_mentions_visible_after_export') {
                $value = $case['extraction'][$key]
                if ($null -ne $value -and $value -isnot [int] -and $value -isnot [long]) {
                    throw 'M7 PDF aggregate counter has an unexpected type.'
                }
                $counts[$key] = if ($null -eq $value) { $null } else { [long]$value }
            }
        }
        [ordered]@{
            case_index = [int]$case.case_index
            status = [string]$case.status
            route = $case['route']
            rendered_pages = if ($null -ne $case['rendered_pages']) { [int]$case['rendered_pages'] } else { $null }
            expected_pages = if ($null -ne $case['expected_pages']) { [int]$case['expected_pages'] } else { $null }
            source_mentions = [int]$case.source_mentions
            extraction = $counts
            artifact_matches_preview = $case['artifact_matches_preview'] -eq $true
            restores_exact_projection = $case['restores_exact_projection'] -eq $true
        }
    }
    $exports = @($rows | Where-Object { $_.status -eq 'exported' })
    $ocrExports = @($exports | Where-Object { $_.route -eq 'confined_ocr' })
    $nativeExports = @($exports | Where-Object { $_.route -eq 'strict_native' })
    $technicalErrors = @($rows | Where-Object { $_.status -in 'error','isolated case','artifact','revision' })
    $integrityFailures = @($exports | Where-Object {
        !$_.artifact_matches_preview -or !$_.restores_exact_projection
    })
    $result = [ordered]@{
        schema = 1
        source_commit = $env:GITHUB_SHA
        worker_sha256 = $env:PSEUDOCRAFT_PDFIUM_WORKER_SHA256
        synthetic_only = $true
        observable = 'durable_txt_export_native_dpapi'
        documents = $rows.Count
        exported = $exports.Count
        exported_confined_ocr = $ocrExports.Count
        exported_strict_native = $nativeExports.Count
        status = if ($probeStatus -ne 0 -or $integrityFailures.Count -gt 0 -or $technicalErrors.Count -gt 0 -or
            $ocrExports.Count -eq 0 -or $nativeExports.Count -eq 0) { 'fail' } else { 'pass' }
        cases = @($rows)
    }
    $result | ConvertTo-Json -Depth 6 | Set-Content -LiteralPath $Report -Encoding utf8
    if ($env:GITHUB_STEP_SUMMARY) {
        "### M7 PDF · Export TXT pseudonymisé (fixtures synthétiques)" | Add-Content -LiteralPath $env:GITHUB_STEP_SUMMARY
        "" | Add-Content -LiteralPath $env:GITHUB_STEP_SUMMARY
        "- Exportés : $($exports.Count)/4 ; OCR LPAC : $($ocrExports.Count) ; natif : $($nativeExports.Count)." | Add-Content -LiteralPath $env:GITHUB_STEP_SUMMARY
        "- Écarts d'intégrité ou de restauration : $($integrityFailures.Count)." | Add-Content -LiteralPath $env:GITHUB_STEP_SUMMARY
    }
    if ($result.status -ne 'pass') { throw 'M7 PDF did not establish both durable export routes without integrity errors.' }
} finally {
    Pop-Location
    Remove-Item -LiteralPath $work -Recurse -Force
}
