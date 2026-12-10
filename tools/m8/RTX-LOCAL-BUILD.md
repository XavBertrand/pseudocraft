# Private RTX qualification on Windows x64 (PR #41)

This is a local development procedure, not a software release or a pack to
redistribute. Use an isolated checkout of candidate b18451814be51901c087c326c8652f7300fda8cc.
Use only the public synthetic corpus built into the qualifier.
The CI worker build proved compilation, not execution on an NVIDIA GPU.

## Build the worker

Prerequisites: native Windows x64 PowerShell 7, Git, Python 3.11+,
rustup, VS 2022 native C++ build tools and Windows SDK,
LLVM x64 with libclang, CMake and Ninja. The successful CI used MSVC
14.44.35207 and Windows SDK 10.0.26100.0. This recipe pins Rust 1.95.0,
the worker Cargo.lock and SDK archives; differing host tools or paths
can change the executable hash. No toolkit installation is needed.
Run this in a fresh PowerShell session: all environment changes are process-only.

From the candidate checkout; use new empty destinations below:

```powershell
$ErrorActionPreference = 'Stop'
$candidate = 'b18451814be51901c087c326c8652f7300fda8cc'
$audit = '78aabb428e589d8c4fcb28d80dcf922dc7c430da'
if ((git rev-parse HEAD).Trim() -ne $candidate) { throw 'Wrong candidate checkout' }
if (git status --porcelain --untracked-files=no) { throw 'Tracked files are not clean' }
$work = Join-Path $env:TEMP ('pseudocraft-rtx-' + [guid]::NewGuid().ToString('N'))
New-Item -ItemType Directory -Path $work | Out-Null
$proof = Join-Path $work 'build-proof'
git fetch --no-tags origin $audit
if ($LASTEXITCODE) { throw 'Cannot fetch the exact build proof' }
git worktree add --detach $proof $audit
if ($LASTEXITCODE) { throw 'Cannot materialize the build proof checkout' }
rustup toolchain install 1.95.0-x86_64-pc-windows-msvc --profile minimal
if ($LASTEXITCODE) { throw 'Cannot provision the pinned Rust compiler' }
$vswhere = "${env:ProgramFiles(x86)}\Microsoft Visual Studio\Installer\vswhere.exe"
$vs = & $vswhere -version '[17.0,18.0)' -latest -products '*' -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 -property installationPath
if (!$vs) { throw 'VS 2022 C++ tools missing' }
& (Join-Path $vs 'Common7\Tools\Launch-VsDevShell.ps1') -Arch amd64 -HostArch amd64 -SkipAutomaticLocation
$env:LIBCLANG_PATH = Join-Path $env:ProgramFiles 'LLVM\bin'
if (!(Test-Path -LiteralPath (Join-Path $env:LIBCLANG_PATH 'libclang.dll') -PathType Leaf)) { throw 'x64 libclang missing' }
$env:CUDA_PATH = Join-Path $work 'sdk'
py -3 (Join-Path $proof 'tools/m8/provision-cuda-build.py') $env:CUDA_PATH
if ($LASTEXITCODE) { throw 'CUDA build-only SDK integrity or provisioning error' }
$env:CUDACXX = Join-Path $env:CUDA_PATH 'bin\nvcc.exe'
$env:PATH = "$(Join-Path $env:CUDA_PATH 'bin');$env:PATH"
$env:CMAKE_GENERATOR = 'Ninja'
$env:CUDAARCHS = '75;86;89'
Get-Command cl.exe,dumpbin.exe,nvcc.exe,ninja.exe,cmake.exe -ErrorAction Stop | Select-Object Name,Source
$env:CARGO_TARGET_DIR = Join-Path $work 'target-worker'
cargo +1.95.0-x86_64-pc-windows-msvc build --manifest-path tools/qwen-cuda-worker/Cargo.toml --release --locked -j 2
if ($LASTEXITCODE) { throw 'Worker build failed' }
$worker = Join-Path $env:CARGO_TARGET_DIR 'release\pseudocraft-qwen-cuda-worker.exe'
$workerBytes = (Get-Item -LiteralPath $worker).Length
$workerSha = (Get-FileHash -LiteralPath $worker -Algorithm SHA256).Hash.ToLowerInvariant()
dumpbin.exe /dependents $worker
if ($LASTEXITCODE) { throw 'Worker PE import inspection failed' }
[pscustomobject]@{ revision = $candidate; worker_bytes = $workerBytes; worker_sha256 = $workerSha; cuda_arch = $env:CUDAARCHS; cuda_toolkit = '12.8.1' }
```

Record the worker hash, size and source commit here, before staging. Do
not replace these by the hosted runner's hash. The build proof uses
the same worker lock (Git blob a125a9159b0956c7578007576d76b3f487b32773).
Its branch diverged at 387ed5d and is used only for the build-only tools;
compile the actual candidate in its own checkout. SDK provisioner verifies
official NVCC 12.8.93, CCCL 12.8.90, cuDART 12.8.90 and cuBLAS 12.8.4.1.
It does not stage a runtime or package nvcuda.dll (the NVIDIA driver must
be installed properly) or the Microsoft CRT.

## Stage the private RTX test inputs

Allow several GiB for the five archives, extracted DLLs, model cache, and build outputs. The five archive names, URLs and hashes are in
`the supply audit’s tools/m8/cuda-upstream-win-x64.json`.
Place only the official archive files under a local input directory.
Use the separate supply-audit checkout that contains this document and set
$supply to its local path. This is not the worker-proof checkout $proof.
Use the pinned audit checked into that supply revision, not a locally
regenerated manifest.

```powershell
$pack = Join-Path $work 'gpu-pack'
$cudaPin = py -3 (Join-Path $supply 'tools/m8/prepare-cuda-local-pack.py') --audit (Join-Path $supply 'tools/m8/cuda-upstream-win-x64-audit.json') --inputs 'C:\private\vendor-zips' --worker $worker --worker-sha256 $workerSha --worker-bytes $workerBytes --worker-commit $candidate --out $pack
if ($LASTEXITCODE) { throw 'GPU pack staging failed' }
```

Use the printed `$cudaPin` from assembly and retain it separately.
The helper preserves notices and never downloads, executes, installs
or redistributes archives. Official notices and an import inventory
do not establish a right to distribute the staged pack.

### CPU ORT and shared models (not in GPU pack)

- **CPU ONNX Runtime** is selected by `tools/m2/runtime-assets.json`.
  Download that exact `windows.url` wheel, check `archive_sha256`, then
  extract the entries under `windows.files` and check each entry by
  its own SHA-256. Use the extracted CPU DLL `onnxruntime/capi/onnxruntime.dll`
  (SHA-256 `913887ea21284567cb3d72e16d003e2c8bb180aeb3045db1cdf9dea8a22d9803`).
  Keep its CPU providers-shared DLL in the same folder and separate
  from the GPU ORT build. Do not copy the GPU DLL over the CPU one.
- **GLiNER** comes from `tools/m3b/model-release.json`. Check the ZIP
  bytes and SHA-256 before extraction; use the directory with the
  five exact files verified against `tools/m2/local-model.sha256`.
- **Qwen** comes from the tag and asset in `tools/m8/contextual-model.json`.
  License Apache-2.0; file `qwen2.5-1.5b-instruct-q4_k_m.gguf`, exact
  size 1117320736 and SHA-256
  `6a1a2eb6d15622bf3c96857206351ba97e1af16c30d7a74ee38970e434e9407e`.
  Use the very same GGUF for both CPU and CUDA.

When building the CPU benchmark driver, close the build shell and open
a fresh native Windows developer shell so SDK variables and PATH do not
leak into execution. Keep the candidate checkout and your pinned input
paths. On the RTX host, disconnect networking after provisioning:

```powershell
$env:CARGO_TARGET_DIR = 'C:\private\target-rtx-probe'
cargo +1.95.0-x86_64-pc-windows-msvc build --offline --locked --release -p anonym-core --features native,local-llm --example m8_cuda_qualification
# If Cargo dependencies are not already cached, run cargo fetch --locked before disconnecting.
py -3 tools/m8/qualify-cuda.py --probe (Join-Path $env:CARGO_TARGET_DIR 'release/examples/m8_cuda_qualification.exe') --gliner $GlinerDir --ort $OrtCpuDll --cuda-ort (Join-Path $pack 'onnxruntime.dll') --gguf $QwenGguf --qwen-worker (Join-Path $pack 'pseudocraft-qwen-cuda-worker.exe') --cuda-manifest (Join-Path $pack 'cuda-manifest.json') --cuda-manifest-sha256 $cudaPin --out 'C:\private\rtx-results'
```

The variables denote validated local paths. The current benchmark requires
native Windows, exactly one physical NVIDIA GPU as index zero visible to
`nvidia-smi`, and the committed development-only corpus. The CPU/RTX report
does not by itself qualify OCR/LPAC/WebView2, model installation, delayed
CUDA DLL dependency closure or licensing. Share only aggregate comparison.json.
