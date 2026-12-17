param([ValidateSet("cpu", "cuda")] [string] $Backend = "cuda")

$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest
if (!$IsWindows -or $env:RUNNER_ENVIRONMENT -ne 'github-hosted' -or
    $env:GITHUB_ACTIONS -ne 'true' -or !$env:RUNNER_TEMP) {
    throw 'The portable probe runs on an ephemeral hosted Windows runner only.'
}
$root = Split-Path -Parent $PSScriptRoot
$zip = Join-Path $root 'target/PseudoCraft-Windows-x64-Portable-DEV.zip'
$staged = Join-Path $env:RUNNER_TEMP 'pseudocraft-eval-smoke'
$manifest = Join-Path $root 'target/eval-windows-package.json'
if (Test-Path -LiteralPath $staged) { throw 'Expected a fresh packaging probe directory.' }
$sha = (Get-FileHash -LiteralPath $zip -Algorithm SHA256).Hash.ToLowerInvariant()
$size = (Get-Item -LiteralPath $zip).Length
$proof = [ordered]@{
    git_sha = $env:GITHUB_SHA
    sha256 = $sha
    bytes = $size
    extracted_launcher_started = $false
    backend = $Backend
    core_without_cuda = $false
    gpu_measured = $false
}
try {
    Expand-Archive -LiteralPath $zip -DestinationPath $staged
    $program = (Get-Item -LiteralPath (Join-Path $staged '_application/PseudoCraft-TXT-EXPERIMENTAL.exe')).FullName
    $launcher = (Get-Item -LiteralPath (Join-Path $staged 'PseudoCraft.exe')).FullName
    $workerPath = Join-Path $staged '_application/assets/pseudocraft-qwen-cuda-worker.exe'
    if ($Backend -eq 'cuda') {
        $worker = Get-Item -LiteralPath $workerPath
        $proof['worker_sha256'] = (Get-FileHash -LiteralPath $worker.FullName).Hash.ToLowerInvariant()
    } elseif (Test-Path -LiteralPath $workerPath) {
        throw 'A CUDA worker is unexpectedly included in the CPU-only ZIP.'
    }
    $imports = Get-Content -Raw -LiteralPath (Join-Path $root 'target/windows-pe-imports.json') | ConvertFrom-Json
    $proof.core_without_cuda = @($imports.'PseudoCraft-TXT-EXPERIMENTAL.exe' | Where-Object {
        $_ -match '^(nvcuda|cudart|cublas|cufft|cudnn|nvrtc|onnxruntime_providers_cuda).*\.dll$'
    }).Count -eq 0
    if (!$proof.core_without_cuda) { throw 'Main executable depends on NVIDIA libraries.' }

    $probe = Start-Process -FilePath $launcher -ArgumentList '--probe' -PassThru -Wait
    $proof['launcher_prerequisite_exit_code'] = $probe.ExitCode
    if ($probe.ExitCode -ne 0) { throw "Extracted launcher prerequisite probe failed: $($probe.ExitCode)" }

    # Do not let the package-only launcher probe consume the cold-cache run.
    $ruleName = 'PseudoCraft-Eval-Launcher-' + [Guid]::NewGuid().ToString('N')
    $launch = $null
    try {
        New-NetFirewallRule -Name $ruleName -DisplayName $ruleName -Program $program -Direction Outbound -Action Block -Profile Any | Out-Null
        $active = Get-NetFirewallRule -Name $ruleName -PolicyStore ActiveStore
        if (!$active -or ($active | Get-NetFirewallApplicationFilter).Program -ine $program) {
            throw 'The packaged app is not covered by the launch-only network rule.'
        }
        $launch = Start-Process -FilePath $launcher -PassThru
        $deadline = [DateTime]::UtcNow.AddSeconds(40)
        do {
            $matches = @(Get-Process -Name 'PseudoCraft-TXT-EXPERIMENTAL' -ErrorAction SilentlyContinue |
                Where-Object { $_.Path -eq $program })
            if ($matches.Count -eq 1) {
                $proof.extracted_launcher_started = $true
                Stop-Process -InputObject $matches[0]
                if (!$matches[0].WaitForExit(5000)) { throw 'Portable probe process did not stop.' }
                break
            }
            Start-Sleep -Milliseconds 250
        } while ([DateTime]::UtcNow -lt $deadline)
        if (!$proof.extracted_launcher_started) { throw 'Extracted launcher did not start its exact application.' }
    } finally {
        if ($launch -and !$launch.HasExited) { Stop-Process -InputObject $launch -ErrorAction SilentlyContinue }
        Remove-NetFirewallRule -Name $ruleName -ErrorAction SilentlyContinue
    }
} finally {
    $proof | ConvertTo-Json | Set-Content -LiteralPath $manifest -Encoding utf8NoBOM
}
