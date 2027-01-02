param(
    [string] $PythonExe = 'C:\Users\bertr\miniforge3\envs\py311_llm\python.exe',
    [switch] $AllowPythonLauncherFallback,
    [ValidateSet("cpu", "cuda")] [string] $Backend = "cpu",
    [switch] $S2,
    [switch] $Names,
    # Recordings. A recording is only reviewed by name.
    [switch] $Audio,
    # The commit of a release: names the ZIP after the version and records it.
    [string] $ReleaseCommit,
    # A trial of the update, never published: a server on this machine, a
    # throwaway key, and the version already written in this copy of the tree.
    [string] $TrialOrigin,
    [string] $TrialKey,
    [string] $TrialVersion
)

$ErrorActionPreference = 'Stop'
# The version with names transcribes recordings. Removing this line takes
# transcription out of it again.
if ($Names) { $Audio = $true }
if ($Audio -and !$Names) { throw 'La transcription nécessite -Names.' }
if ($Names -and !$S2) { throw 'Le dictionnaire des noms nécessite -S2.' }
if ($Names -and $Backend -ne 'cpu') { throw 'Le dictionnaire des noms nécessite le backend CPU.' }
if ($S2 -and $Backend -ne 'cpu') { throw 'Le profil portable S2 est uniquement qualifié sur CPU.' }
if ($ReleaseCommit -and !$Names) { throw 'Une version publiée se construit avec -Names.' }
if ($ReleaseCommit -and $ReleaseCommit -cnotmatch '^[0-9a-f]{40}$') { throw 'Commit de publication invalide.' }
$trial = [bool]($TrialOrigin -or $TrialKey -or $TrialVersion)
if ($trial) {
    if ($ReleaseCommit) { throw "Une version publiée ne peut pas être une version d'essai." }
    if (!$Names) { throw "L'essai de mise à jour se construit avec -Names." }
    if ($TrialOrigin -cnotmatch '^http://127\.0\.0\.1:[1-9][0-9]{0,4}$' -or $TrialKey -cnotmatch '^[0-9a-f]{64}$' -or
        $TrialVersion -cnotmatch '^(0|[1-9][0-9]*)(\.(0|[1-9][0-9]*)){2}$') {
        throw "Origine, clé ou version d'essai invalide."
    }
}
$PSNativeCommandUseErrorActionPreference = $false
[Console]::OutputEncoding = [Text.UTF8Encoding]::new($false)

function Invoke-Checked([string] $Label, [string] $Tool, [string[]] $Arguments) {
    Write-Host $Label
    & $Tool @Arguments
    if ($LASTEXITCODE -ne 0) { throw "$Label (code $LASTEXITCODE)." }
}

function Get-PinnedArchive([string] $Url, [string] $Path, [string] $Sha256) {
    if ($Url -notlike 'https://*' -or $Sha256 -notmatch '^[0-9a-f]{64}$') {
        throw 'URL HTTPS ou empreinte SHA-256 invalide dans la configuration du build.'
    }
    Invoke-WebRequest -Uri $Url -OutFile $Path -TimeoutSec 120 -AllowInsecureRedirect:$false
    if ((Get-FileHash -LiteralPath $Path).Hash -ne $Sha256) {
        throw "Empreinte SHA-256 incorrecte pour $([IO.Path]::GetFileName($Path))."
    }
}

function Test-PortableZip([string] $Zip, [string] $Stage, [string] $ReadMe, [string] $ReadMeName, [string] $Commit) {
    $expected = [Collections.Generic.Dictionary[string,string]]::new([StringComparer]::Ordinal)
    foreach ($file in Get-ChildItem -LiteralPath $Stage -File -Recurse -Force) {
        if ($file.Name -match '^(msvcp|vcruntime|concrt|vcomp|ucrtbase|api-ms-win-crt-).*\.dll$' -or
            $file.Name -match '^(MicrosoftEdgeWebView2.*|msedgewebview2|vc_redist.*)\.exe$|^WebView2Loader\.dll$') {
            throw "Runtime Microsoft inattendu dans le paquet : $($file.Name)."
        }
        $relative = [IO.Path]::GetRelativePath($Stage, $file.FullName).Replace('\', '/')
        $expected.Add("_application/$relative", $file.FullName)
    }
    $expected.Add('PseudoCraft.exe', (Join-Path $Stage 'PseudoCraft-Prerequisites.exe'))
    $expected.Add($ReadMeName, $ReadMe)
    if ($Commit) {
        $recorded = Join-Path $Stage '../release-commit.txt'
        Set-Content -LiteralPath $recorded -Value $Commit -Encoding Ascii
        $expected.Add('VERSION.txt', $recorded)
    }
    $archive = [IO.Compression.ZipFile]::OpenRead($Zip)
    try {
        foreach ($entry in $archive.Entries) {
            $name = $entry.FullName.Replace('\', '/')
            if ($name.EndsWith('/')) { continue }
            if (!$expected.ContainsKey($name)) {
                throw "Entrée inattendue ou en double dans le ZIP : $($entry.FullName)."
            }
            $stream = $entry.Open()
            try {
                $actual = (Get-FileHash -InputStream $stream).Hash
            } finally { $stream.Dispose() }
            if ($actual -cne (Get-FileHash -LiteralPath $expected[$name]).Hash) {
                throw "Contenu différent de l’assemblage vérifié : $($entry.FullName)."
            }
            [void]$expected.Remove($name)
        }
        if ($expected.Count) { throw "Fichiers manquants dans le ZIP : $($expected.Keys -join ', ')." }
    } finally { $archive.Dispose() }
}

$step = 'Vérification des prérequis'
try {
    $root = Split-Path -Parent $PSScriptRoot
    Set-Location -LiteralPath $root
    if (!$IsWindows -or $PSVersionTable.PSVersion -lt [version]'7.4' -or
        [Runtime.InteropServices.RuntimeInformation]::OSArchitecture -ne 'X64' -or
        [Runtime.InteropServices.RuntimeInformation]::ProcessArchitecture -ne 'X64' -or
        [Environment]::OSVersion.Version.Build -lt 22000 -or $root -notmatch '^[a-z]:\\') {
        throw "Utilisez Windows 11 x64 et PowerShell 7.4+ x64, avec l’instantané sur un lecteur Windows local."
    }
    if (![string]::IsNullOrWhiteSpace($env:LIBCLANG_PATH)) {
        $clangPath = $env:LIBCLANG_PATH
        $clangNames = 'libclang.dll', 'clang.dll'
        if (Test-Path -LiteralPath $clangPath -PathType Container) {
            $clangLibraries = $clangNames | ForEach-Object { Join-Path $clangPath $_ }
            if ((Split-Path -Leaf $clangPath) -eq 'lib') {
                $clangBin = Join-Path $clangPath '../bin'
                $clangLibraries += @($clangNames | ForEach-Object { Join-Path $clangBin $_ })
            }
        } elseif ((Split-Path -Leaf $clangPath) -in $clangNames) {
            $clangLibraries = @($clangPath)
        } else {
            $clangLibraries = @()
        }
        if (!($clangLibraries | Where-Object { Test-Path -LiteralPath $_ -PathType Leaf })) {
            throw "LIBCLANG_PATH pointe vers « $clangPath ». La compilation du runtime Qwen requiert libclang.dll ou clang.dll. Installez LLVM pour Windows x64 et indiquez le dossier contenant la DLL."
        }
    }
    foreach ($tool in 'node.exe', 'npm.cmd', 'rustup.exe', 'cargo.exe') {
        if (!(Get-Command $tool -CommandType Application -ErrorAction SilentlyContinue)) {
            throw "Outil Windows absent du PATH : $tool. Vérifiez Node.js 24 x64 avec npm et Rustup."
        }
    }
    $node = & node.exe -p 'process.platform + " " + process.arch + " " + process.versions.node'
    if ($LASTEXITCODE -ne 0 -or $node -notmatch '^win32 x64 24\.') {
        throw 'Installez Node.js 24 x64 pour Windows et vérifiez le PATH Windows.'
    }
    $allowFallback = $AllowPythonLauncherFallback -or !$PSBoundParameters.ContainsKey('PythonExe')
    if ([string]::IsNullOrWhiteSpace($PythonExe) -or ![IO.Path]::IsPathFullyQualified($PythonExe)) {
        throw 'Indiquez un chemin Windows absolu pour Python avec --python-exe.'
    }
    $pythonCommand = $PythonExe
    $pythonPrefix = @()
    if (!(Test-Path -LiteralPath $PythonExe -PathType Leaf)) {
        if (!$allowFallback) {
            throw "Exécutable Python introuvable : $PythonExe"
        }
        $launcher = Get-Command 'py.exe' -CommandType Application -ErrorAction SilentlyContinue
        if (!$launcher) {
            throw "Python introuvable à $PythonExe et py.exe absent du PATH Windows. Indiquez un chemin avec --python-exe."
        }
        $pythonCommand = $launcher.Source
        $pythonPrefix = @('-3')
    }
    Invoke-Checked 'Vérification de Python 3.11 ou supérieur' $pythonCommand ($pythonPrefix + @(
        '-c', 'import sys; sys.exit(0 if sys.version_info >= (3, 11) else "Python 3.11 ou superieur est requis.")'
    ))
    $target = 'x86_64-pc-windows-msvc'
    $env:RUSTUP_TOOLCHAIN = "1.95.0-$target"
    $rust = & rustup.exe toolchain list
    if ($LASTEXITCODE -ne 0 -or !($rust -match "^$($env:RUSTUP_TOOLCHAIN)(\s|$)")) {
        throw "Installez le toolchain Windows avec rustup toolchain install $($env:RUSTUP_TOOLCHAIN) --profile minimal."
    }
    Invoke-Checked 'Vérification de Cargo MSVC' 'cargo.exe' @('--version')

    $buildTools = & (Join-Path $PSScriptRoot 'select-windows-build-tools.ps1')
    if (!(Get-Command 'ninja.exe' -CommandType Application -ErrorAction SilentlyContinue)) {
        throw 'Ninja est introuvable dans le PATH Windows après initialisation du toolset MSVC.'
    }

    # Keep CMake on the vcvarsall toolset for both llama.cpp builds. The Visual
    # Studio generator can select a newer default toolset independently of PATH.
    $env:CMAKE_GENERATOR = 'Ninja'
    $env:CMAKE_C_COMPILER = $buildTools.Compiler.Replace('\', '/')
    $env:CMAKE_CXX_COMPILER = $env:CMAKE_C_COMPILER
    $env:CMAKE_LINKER = $buildTools.Linker.Replace('\', '/')
    $env:CARGO_TARGET_X86_64_PC_WINDOWS_MSVC_LINKER = $buildTools.Linker
    $env:CARGO_TARGET_DIR = Join-Path $root 'target'
    Remove-Item Env:RUSTFLAGS, Env:CARGO_ENCODED_RUSTFLAGS, Env:CARGO_TARGET_X86_64_PC_WINDOWS_MSVC_RUSTFLAGS -ErrorAction SilentlyContinue
    $out = (New-Item -ItemType Directory -Path $env:CARGO_TARGET_DIR).FullName
    $desktop = Join-Path $root 'apps/desktop'
    $step = 'Installation des dépendances npm et vérification de Tauri'
    Push-Location -LiteralPath $desktop
    try {
        Invoke-Checked 'Installation npm depuis le verrou' 'npm.cmd' @('ci')
        Invoke-Checked 'Vérification des versions Tauri' 'npm.cmd' @('run', 'check:tauri')
    } finally { Pop-Location }

    $step = 'Préparation vérifiée de PDFium et compilation du worker confiné'
    $pdfium = Join-Path $out 'pdfium'
    $wheel = Join-Path $out 'pypdfium2-5.15.2-py3-none-win_amd64.whl'
    $wheelUrl = 'https://files.pythonhosted.org/packages/fe/7f/8aa446529fa14523e5c18f89e823afc95526689f76a75efe68a82a10d850/'
    Get-PinnedArchive ($wheelUrl + (Split-Path -Leaf $wheel)) $wheel '74d1bace34fb01c660d0b64344d5a4b7d276942b7c6623c88ab59ea21c5acfbd'
    Invoke-Checked 'Extraction de la DLL PDFium épinglée' $pythonCommand ($pythonPrefix + @(
        'research/pdf-compat/pdfium-worker/windows_asset.py', $wheel, $pdfium
    ))
    $env:RUSTFLAGS = '-C target-feature=+crt-static'
    $workerTarget = Join-Path $out 'production-pdfium'
    $linkMap = Join-Path $out 'worker.map'
    try {
        Invoke-Checked 'Compilation MSVC du worker PDFium avec CRT statique' 'cargo.exe' @(
            'rustc', '--locked', '--release', '--target-dir', $workerTarget, '--target', $target,
            '--manifest-path', 'crates/pdfium-worker/Cargo.toml', '--features', 'windows-confined',
            '--', '-C', "link-arg=/MAP:$linkMap"
        )
    } finally { Remove-Item Env:RUSTFLAGS }
    $worker = Join-Path $pdfium 'pseudocraft-pdfium-worker.exe'
    Copy-Item -LiteralPath (Join-Path $workerTarget "$target/release/pseudocraft-pdfium-worker.exe") -Destination $worker
    $env:PSEUDOCRAFT_PDFIUM_WORKER_SHA256 = (Get-FileHash -LiteralPath $worker).Hash.ToLowerInvariant()

    $cudaWorker = $null
    $features = if ($Names) { 'names-dictionary' } elseif ($S2) { 's2-portable' } else { 'experimental' }
    $tauriConfig = if ($S2) { 'src-tauri/tauri.s2-portable.conf.json' } else { 'src-tauri/tauri.m3b-experimental.conf.json' }
    Remove-Item Env:PSEUDOCRAFT_AUDIO_WORKER_SHA256, Env:VITE_AUDIO, Env:VITE_NAMES -ErrorAction SilentlyContinue
    Remove-Item Env:PSEUDOCRAFT_UPDATE_TRIAL_ORIGIN, Env:PSEUDOCRAFT_UPDATE_TRIAL_KEY -ErrorAction SilentlyContinue
    if ($Names) { $env:VITE_NAMES = '1' }
    $audioWorker = $null
    if ($Audio) {
        $features = "$features,audio"
        $step = 'Compilation du processus de transcription confiné'
        $audioTarget = Join-Path $out 'audio-worker'
        # From its own directory, so that its .cargo/config.toml applies: the
        # portable AVX2 engine and the static CRT. Its build script refuses an
        # engine tuned to this machine.
        Push-Location -LiteralPath (Join-Path $root 'crates/audio-worker')
        try {
            Invoke-Checked $step 'cargo.exe' @(
                'build', '--locked', '--release', '--target-dir', $audioTarget, '--target', $target,
                '--bin', 'pseudocraft-audio-worker'
            )
        } finally { Pop-Location }
        $audioWorker = Join-Path $audioTarget "$target/release/pseudocraft-audio-worker.exe"
        $env:PSEUDOCRAFT_AUDIO_WORKER_SHA256 = (Get-FileHash -LiteralPath $audioWorker).Hash.ToLowerInvariant()
        $env:VITE_AUDIO = '1'
    }
    if ($trial) {
        $built = (Get-Content -LiteralPath (Join-Path $desktop 'src-tauri/tauri.conf.json') -Raw | ConvertFrom-Json).version
        if ($built -cne $TrialVersion) { throw "Cette copie n'est pas à la version d'essai : lancez le build depuis WSL." }
        $features = "$features,update-trial"
        $env:PSEUDOCRAFT_UPDATE_TRIAL_ORIGIN = $TrialOrigin
        $env:PSEUDOCRAFT_UPDATE_TRIAL_KEY = $TrialKey
        Write-Host 'ESSAI DE MISE À JOUR — ne pas publier.'
    }
    Remove-Item Env:PSEUDOCRAFT_EVAL_QWEN_CUDA_WORKER_SHA256, Env:PSEUDOCRAFT_EVAL_QWEN_CUDA_WORKER_BYTES -ErrorAction SilentlyContinue
    if ($Backend -eq 'cuda') {
        $features = 'experimental,cuda'
        $step = 'Compilation isolée du worker CUDA facultatif'
        # Build-only tools: never stage the NVIDIA SDK, DLLs, or its installer.
        $cudaSdk = Join-Path $out 'cuda-sdk-build-only'
        # nvcc needs room for the generated object path and its .d suffix.
        $cudaWorkerTarget = Join-Path $out 'cu'
        Invoke-Checked 'Approvisionnement vérifié des outils de compilation CUDA' $pythonCommand ($pythonPrefix + @(
            'tools/m8/provision-cuda-build.py', $cudaSdk
        ))
        $buildEnv = @{}
        foreach ($name in 'PATH', 'CUDA_PATH', 'CUDACXX', 'CUDAARCHS', 'CMAKE_CUDA_HOST_COMPILER', 'CARGO_TARGET_DIR') {
            $buildEnv[$name] = [Environment]::GetEnvironmentVariable($name, 'Process')
        }
        try {
            $env:CUDA_PATH = $cudaSdk
            $env:CUDACXX = Join-Path $cudaSdk 'bin/nvcc.exe'
            $env:CUDAARCHS = '75;86;89'
            $env:CMAKE_CUDA_HOST_COMPILER = $env:CMAKE_CXX_COMPILER
            $env:Path = "$(Join-Path $cudaSdk 'bin');$env:Path"
            $env:CARGO_TARGET_DIR = $cudaWorkerTarget
            Invoke-Checked 'Compilation MSVC du worker CUDA' 'cargo.exe' @(
                'build', '--locked', '--release', '--target', $target, '--manifest-path',
                'tools/qwen-cuda-worker/Cargo.toml', '-j', '2'
            )
        } finally {
            foreach ($name in $buildEnv.Keys) {
                if ($null -eq $buildEnv[$name]) {
                    Remove-Item -LiteralPath "Env:$name" -ErrorAction SilentlyContinue
                } else {
                    [Environment]::SetEnvironmentVariable($name, $buildEnv[$name], 'Process')
                }
            }
        }
        $cudaWorker = Join-Path $cudaWorkerTarget "$target/release/pseudocraft-qwen-cuda-worker.exe"
        $env:PSEUDOCRAFT_EVAL_QWEN_CUDA_WORKER_SHA256 = (Get-FileHash -LiteralPath $cudaWorker).Hash.ToLowerInvariant()
        $env:PSEUDOCRAFT_EVAL_QWEN_CUDA_WORKER_BYTES = (Get-Item -LiteralPath $cudaWorker).Length.ToString()

    }

    $step = "Compilation de l’application Tauri Windows x64"
    Push-Location -LiteralPath $desktop
    try {
        Invoke-Checked $step 'npm.cmd' @(
            'run', 'tauri', '--', 'build', '--target', $target, '--features', $features,
            '--config', $tauriConfig, '--no-bundle', '--ci', '--', '--locked'
        )
    } finally { Pop-Location }

    $step = "Préparation vérifiée d’ONNX Runtime et collecte des notices"
    $runtime = (Get-Content -LiteralPath 'tools/m2/runtime-assets.json' -Raw | ConvertFrom-Json -AsHashtable).windows
    $ortZip = Join-Path $out 'ort.zip'
    $ortExpanded = Join-Path $out 'ort-expanded'
    $ort = (New-Item -ItemType Directory -Path (Join-Path $out 'ort')).FullName
    Get-PinnedArchive $runtime.url $ortZip $runtime.archive_sha256
    Expand-Archive -LiteralPath $ortZip -DestinationPath $ortExpanded
    foreach ($name in $runtime.files.Keys) {
        Copy-Item -LiteralPath (Join-Path $ortExpanded $name) -Destination $ort
    }
    $notices = Join-Path $out 'distribution-notices'
    $noticeArgs = $pythonPrefix + @('tools/m3b/collect-distribution-notices.py', $notices)
    if ($Backend -eq 'cuda') { $noticeArgs += '--cuda-worker' }
    if ($Audio) { $noticeArgs += '--audio-worker' }
    if ($Names) { $noticeArgs += '--models' }
    Invoke-Checked 'Collecte des notices du graphe verrouillé' $pythonCommand $noticeArgs

    $step = 'Assemblage et contrôle du ZIP portable léger'
    $prerequisites = Join-Path $out 'prerequisites'
    $stage = Join-Path $out 'experimental-package'
    $zipName = 'PseudoCraft-Windows-x64-Portable-DEV.zip'
    if ($ReleaseCommit) {
        $version = (Get-Content -LiteralPath (Join-Path $desktop 'src-tauri/tauri.conf.json') -Raw | ConvertFrom-Json).version
        $zipName = "PseudoCraft-$version-Windows-x64.zip"
    }
    # The official name: the application refuses any other.
    if ($trial) { $zipName = "PseudoCraft-$TrialVersion-Windows-x64.zip" }
    $zip = Join-Path $out $zipName
    $readMe = Join-Path $root 'docs/windows-light-validation.md'
    $readMeName = 'LISEZ-MOI-READ-ME.md'
    if ($Names) {
        $readMe = Join-Path $root 'docs/lisez-moi-0.2.0.md'
        $readMeName = 'LISEZ-MOI.txt'
    }
    & ./tools/m3b/build-windows-prerequisites.ps1 -Destination $prerequisites -Csc $buildTools.Csc -CrtDirectory $buildTools.CrtDirectory
    & ./tools/m3b/assemble-experimental.ps1 `
        -Executable (Join-Path $out "$target/release/pseudocraft.exe") `
        -RuntimeDirectory $ort -Destination $stage -NoticeDirectory $notices `
        -PrerequisiteChecker (Join-Path $prerequisites 'PseudoCraft-Prerequisites.exe') -PdfiumDirectory $pdfium -CudaWorker $cudaWorker -AudioWorker $audioWorker -Names:$Names
    if ($Backend -eq 'cpu') {
        $gpu = Get-ChildItem -LiteralPath $stage -File -Recurse |
            Where-Object Name -Match '^(?:pseudocraft-qwen-cuda-worker\.exe|(?:nvcuda|cudart|cublas|cufft|cudnn|nvrtc|onnxruntime_providers_cuda).*\.dll)$'
        if ($gpu) { throw 'Un composant CUDA est présent dans le paquet CPU.' }
    }
    & ./tools/m3b/inspect-windows-imports.ps1 -Stage $stage -Evidence (Join-Path $out 'windows-pe-imports.json') -Dumpbin $buildTools.Dumpbin
    & ./tools/m3b/pack-windows-portable.ps1 -Stage $stage -Portable $zip -ReadMe $readMe -ReadMeName $readMeName -Commit $ReleaseCommit
    Test-PortableZip $zip $stage $readMe $readMeName $ReleaseCommit
    $hash = (Get-FileHash -LiteralPath $zip).Hash.ToLowerInvariant()
    Write-Output "ZIP SHA-256 : $hash"
} catch {
    [Console]::Error.WriteLine("Échec — ${step} : $($_.Exception.Message)")
    exit 1
}
