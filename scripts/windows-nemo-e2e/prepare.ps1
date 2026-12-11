# Build-time provisioning only. No weights or graph bodies leave this runner.
param([switch]$Qwen3, [string]$AssetReleaseDir)

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $true
if (!$IsWindows -or $env:RUNNER_ENVIRONMENT -ne 'github-hosted' -or
    $env:GITHUB_ACTIONS -ne 'true' -or !$env:RUNNER_TEMP) {
    throw 'This provisioning probe requires an ephemeral GitHub-hosted Windows runner.'
}
$root = Join-Path $env:RUNNER_TEMP 'pseudocraft-nemo-n78'
New-Item -ItemType Directory -Path $root | Out-Null
$upstream = Join-Path $root 'nemo-upstream'
$assets = Join-Path $root 'assets'
$venv = Join-Path $root 'converter'
python -m pip install uv==0.13.13
$bootstrapPython = (Get-Command python -CommandType Application | Select-Object -First 1).Source
python -m uv venv --python $bootstrapPython $venv
$converter = Join-Path $venv 'Scripts/python.exe'
$packages = @(
    'torch==2.14.1+cpu', 'gliner2==2.1.0', 'transformers==5.8.0', 'tokenizers==0.22.2',
    'fastapi==0.141.1', 'uvicorn==0.40.0', 'safetensors==0.8.0',
    'sympy==1.14.0', 'mpmath==1.3.0', 'huggingface-hub==1.33.0',
    'onnx==1.20.1', 'onnxruntime==1.24.3', 'protobuf==6.33.5', 'ml_dtypes==0.5.4', 'flatbuffers==25.12.19'
)
python -m uv pip install --python $converter --extra-index-url https://download.pytorch.org/whl/cpu @packages
python -m uv pip check --python $converter
git init $upstream
git -C $upstream fetch --depth=1 https://github.com/NVIDIA-NeMo/Anonymizer.git $env:PINNED_NEMO
git -C $upstream checkout --detach FETCH_HEAD
if ($Qwen3) {
    python -B tools/nemo-compatible/provision_assets.py $assets --only gliner2 --fetch
    python -B tools/nemo-compatible/provision_assets.py $assets --only qwen3 --fetch
} else {
    python -B tools/nemo-compatible/provision_assets.py $assets --fetch
}
$hf = Join-Path $assets 'hf'
$snapshot = Join-Path $hf ('models--fastino--gliner2-privacy-filter-PII-multi/snapshots/' + $env:PINNED_CHECKPOINT)
$graphs = Join-Path $root 'graphs'
$env:HF_HUB_CACHE = $hf
$env:HF_HUB_OFFLINE = '1'
$env:TRANSFORMERS_OFFLINE = '1'
$env:HF_HUB_DISABLE_TELEMETRY = '1'
& $converter -B tools/nemo-compatible/gliner2_ab.py --nemo-src $upstream --snapshot $snapshot --output $graphs
Copy-Item -LiteralPath (Join-Path $snapshot 'tokenizer.json') -Destination $graphs
$pins = @{
    'encoder.onnx' = 'b43a1d1cea66f17f0ffe018e7844c91d387c5d0edad8e92ee28e30cb2ccff6fd'
    'head.onnx' = '7ef20d905f9e21e4a10e699c05fa1900e764849aa9737dc8fdf10cebaab5c894'
    'tokenizer.json' = 'f6df10ec83bea993035b2dd7c39345a3d4fcf23421c2adb6cb4ffc1e6d1bc4b5'
}
$graphBytes = @{}
foreach ($name in $pins.Keys) {
    $file = Get-Item -LiteralPath (Join-Path $graphs $name)
    $graphBytes[$name] = $file.Length
    if ((Get-FileHash -LiteralPath $file.FullName -Algorithm SHA256).Hash -ine $pins[$name]) {
        throw 'Generated graphs differ from the qualified pins. No alternate graph will be accepted.'
    }
}
$report = Get-Content -LiteralPath (Join-Path $graphs 'ab-report.json') -Raw | ConvertFrom-Json
$evidence = New-Item -ItemType Directory -Force -Path 'target/nemo-windows-evidence'
[ordered]@{
    candidate = $env:GITHUB_SHA
    preparation_python = (& $converter --version)
    upstream = $env:PINNED_NEMO
    checkpoint = $env:PINNED_CHECKPOINT
    qualified_ab_functional = $report.qualified_ab_functional
    raw_encoder_within_tolerance = $report.raw_encoder_within_tolerance
    graph_sha256 = $pins
    graph_bytes = $graphBytes
} | ConvertTo-Json -Depth 4 | Set-Content -LiteralPath (Join-Path $evidence.FullName 'prep.json') -Encoding utf8NoBOM
if ($AssetReleaseDir) {
    if (!$Qwen3 -or $env:GITHUB_REF -ne 'refs/heads/assets/nemo-evaluation-models-v1') {
        throw 'Model release staging is only available to the isolated asset workflow.'
    }
    $archive = Join-Path $AssetReleaseDir 'gliner2-fp32-v1.zip'
    python -B tools/nemo-compatible/build_gliner2_pack.py --graphs $graphs --checkpoint $snapshot --output $archive
}
# Keep only the runtime payload in the qualification working area.
Remove-Item -Recurse -Force -LiteralPath $venv, $upstream, $hf
