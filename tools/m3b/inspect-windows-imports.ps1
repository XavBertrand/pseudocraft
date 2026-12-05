param(
    [Parameter(Mandatory = $true)][string] $Stage,
    [Parameter(Mandatory = $true)][string] $Evidence
)
$ErrorActionPreference = 'Stop'
$vswhere = Join-Path ${env:ProgramFiles(x86)} 'Microsoft Visual Studio/Installer/vswhere.exe'
$vs = & $vswhere -latest -products '*' -version '[17.0,18.0)' -property installationPath
if (!$vs) { throw 'MSVC is required for PE import inspection.' }
$dumpbin = Get-ChildItem -LiteralPath (Join-Path $vs 'VC/Tools/MSVC') -Directory |
    Where-Object Name -Match '^\d+(\.\d+)+$' |
    Sort-Object { [version]$_.Name } -Descending |
    ForEach-Object { Join-Path $_.FullName 'bin/Hostx64/x64/dumpbin.exe' } |
    Where-Object { Test-Path -LiteralPath $_ -PathType Leaf } |
    Select-Object -First 1
if (!$dumpbin) { throw 'Cannot locate dumpbin from the build toolset.' }
$result = [ordered]@{}
foreach ($name in 'PseudoCraft-TXT-EXPERIMENTAL.exe', 'PseudoCraft-Prerequisites.exe',
                  'assets/onnxruntime.dll', 'assets/onnxruntime_providers_shared.dll',
                  'assets/pdfium.dll', 'assets/pseudocraft-pdfium-worker.exe') {
    $pe = (Get-Item -LiteralPath (Join-Path $Stage $name)).FullName
    $imports = & $dumpbin /nologo /dependents $pe
    if ($LASTEXITCODE -ne 0) { throw "Cannot inspect PE: $name" }
    $dlls = @($imports | ForEach-Object {
        if ($_ -match '^\s+([A-Za-z0-9._-]+\.dll)\s*$') { $Matches[1].ToLowerInvariant() }
    } | Sort-Object -Unique)
    if ($dlls.Count -eq 0) { throw "No PE imports found for $name" }
    if ($name -eq 'PseudoCraft-Prerequisites.exe') {
        if ($dlls -notcontains 'mscoree.dll' -or ($dlls -match '^(msvcp|vcruntime|webview2loader)')) {
            throw 'The packaged diagnostic must not itself require the missing runtimes.'
        }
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
$result | ConvertTo-Json -Depth 4 | Set-Content -LiteralPath $Evidence -Encoding utf8
Write-Output 'PE imports checked: the independent diagnostic imports the OS .NET loader; ONNX Runtime needs all four system VC++ DLLs; PDFium and the worker do not import those DLLs.'
