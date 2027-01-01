param(
    [Parameter(Mandatory = $true)][string] $Stage,
    [Parameter(Mandatory = $true)][string] $Evidence,
    [string] $Dumpbin
)
$ErrorActionPreference = 'Stop'
if (!$Dumpbin) {
    # Keep the existing windows-2022 CI runner discovery.
    $vswhere = Join-Path ${env:ProgramFiles(x86)} 'Microsoft Visual Studio/Installer/vswhere.exe'
    $vs = & $vswhere -latest -products '*' -version '[17.0,18.0)' -property installationPath
    if (!$vs) { throw 'MSVC is required for PE import inspection.' }
    $Dumpbin = Get-ChildItem -LiteralPath (Join-Path $vs 'VC/Tools/MSVC') -Directory |
        Where-Object Name -Match '^\d+(\.\d+)+$' |
        Sort-Object { [version]$_.Name } -Descending |
        ForEach-Object { Join-Path $_.FullName 'bin/Hostx64/x64/dumpbin.exe' } |
        Where-Object { Test-Path -LiteralPath $_ -PathType Leaf } |
        Select-Object -First 1
    if (!$Dumpbin) { throw 'Cannot locate dumpbin from the build toolset.' }
}
$result = [ordered]@{}
$files = @('PseudoCraft-TXT-EXPERIMENTAL.exe', 'PseudoCraft-Prerequisites.exe',
           'assets/onnxruntime.dll', 'assets/onnxruntime_providers_shared.dll',
           'assets/pdfium.dll', 'assets/pseudocraft-pdfium-worker.exe')
if (Test-Path -LiteralPath (Join-Path $Stage 'assets/pseudocraft-qwen-cuda-worker.exe') -PathType Leaf) {
    $files += 'assets/pseudocraft-qwen-cuda-worker.exe'
}
if (Test-Path -LiteralPath (Join-Path $Stage 'assets/pseudocraft-audio-worker.exe') -PathType Leaf) {
    $files += 'assets/pseudocraft-audio-worker.exe'
}
foreach ($name in $files) {
    $pe = (Get-Item -LiteralPath (Join-Path $Stage $name)).FullName
    $imports = & $dumpbin /nologo /dependents $pe
    if ($LASTEXITCODE -ne 0) { throw "Cannot inspect PE: $name" }
    $dlls = @($imports | ForEach-Object {
        if ($_ -match '^\s+([A-Za-z0-9._-]+\.dll)\s*$') { $Matches[1].ToLowerInvariant() }
    } | Sort-Object -Unique)
    if ($name -eq 'PseudoCraft-Prerequisites.exe') {
        # An inbox csc x64 IL-only image can have a CLR header and no native
        # import table. Treat that as managed only after checking the PE.
        $stream = [IO.File]::OpenRead($pe)
        try {
            $reader = [System.Reflection.PortableExecutable.PEReader]::new($stream)
            try {
                $headers = $reader.PEHeaders
                $clr = $headers.CorHeader
                $ilOnly = [System.Reflection.PortableExecutable.CorFlags]::ILOnly
                $nativeEntryPoint = [System.Reflection.PortableExecutable.CorFlags]::NativeEntryPoint
                if (!$reader.HasMetadata -or !$clr -or $headers.CoffHeader.Machine -ne 'Amd64' -or
                    !($clr.Flags -band $ilOnly) -or ($clr.Flags -band $nativeEntryPoint) -or
                    ($dlls | Where-Object { $_ -cne 'mscoree.dll' })) {
                    throw 'The packaged diagnostic must be x64 managed IL with only optional mscoree.dll native import.'
                }
                $result['diagnostic_pe_kind'] = 'AMD64 IL-only CLR image'
            } finally { $reader.Dispose() }
        } finally { $stream.Dispose() }
    } elseif ($dlls.Count -eq 0) {
        throw "No PE imports found for $name"
    }
    $result[$name] = $dlls
}
$crt = 'msvcp140.dll', 'msvcp140_1.dll', 'vcruntime140.dll', 'vcruntime140_1.dll'
foreach ($name in $crt) {
    if ($result['assets/onnxruntime.dll'] -notcontains $name) {
        throw "The ONNX Runtime CRT inventory changed; re-evaluate the diagnostic floor: $name"
    }
}
foreach ($worker in 'assets/pseudocraft-pdfium-worker.exe', 'assets/pdfium.dll') {
    if ($result[$worker] -match '^(msvcp|vcruntime|webview2loader)') {
        throw "An unexpected dynamic runtime dependency appeared in the confined worker payload: $worker"
    }
}
# The application must remain loadable without NVIDIA libraries. CUDA may
# appear in the independently launched worker only.
foreach ($name in $files | Where-Object { $_ -ne 'assets/pseudocraft-qwen-cuda-worker.exe' }) {
    if ($result[$name] -match '^(nvcuda|cudart|cublas|cufft|cudnn|nvrtc|onnxruntime_providers_cuda).*\.dll$') {
        throw "Unexpected mandatory CUDA import in $name"
    }
}
$result | ConvertTo-Json -Depth 4 | Set-Content -LiteralPath $Evidence -Encoding utf8
Write-Output 'PE imports checked: the independent diagnostic is an x64 IL-only .NET Framework assembly; ONNX Runtime needs all four system VC++ DLLs; PDFium and the worker do not import those DLLs.'
