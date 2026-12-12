param(
    [Parameter(Mandatory = $true)][string] $Executable,
    [Parameter(Mandatory = $true)][string] $BaselineZip,
    [Parameter(Mandatory = $true)][string] $BaselineApplication,
    [Parameter(Mandatory = $true)][string] $OutputDirectory,
    [Parameter(Mandatory = $true)][string] $Dumpbin
)
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$readme = Join-Path $root 'docs/windows-s2-experimental.md'
$output = (New-Item -ItemType Directory -Path $OutputDirectory).FullName
$stage = Join-Path $output 'application'
$zip = Join-Path $output 'PseudoCraft-S2-no2-EXPERIMENTAL-Windows-x64-CPU.zip'
$assets = Join-Path $BaselineApplication 'assets'
$notices = Join-Path $BaselineApplication 'licenses/distribution'
$checker = Join-Path $BaselineApplication 'PseudoCraft-Prerequisites.exe'
$baseline = [IO.Compression.ZipFile]::OpenRead($BaselineZip)
try {
    foreach ($file in Get-ChildItem -LiteralPath $BaselineApplication -File -Recurse) {
        $leaf = [IO.Path]::GetRelativePath($BaselineApplication, $file.FullName).Replace('\', '/')
        if ($leaf -notmatch '^(assets/|licenses/|PseudoCraft-Prerequisites\.exe$)') { continue }
        $entry = $baseline.GetEntry("_application/$leaf")
        if (!$entry) { throw "Missing reference asset $leaf" }
        $stream = $entry.Open()
        try {
            if ((Get-FileHash -InputStream $stream).Hash -cne (Get-FileHash -LiteralPath $file.FullName).Hash) {
                throw "Reference asset differs from the original CPU ZIP: $leaf"
            }
        } finally { $stream.Dispose() }
    }
} finally { $baseline.Dispose() }

$pin = (Get-FileHash -LiteralPath (Join-Path $assets 'pseudocraft-pdfium-worker.exe')).Hash.ToLowerInvariant()
if ($env:PSEUDOCRAFT_PDFIUM_WORKER_SHA256 -cne $pin) { throw 'The PDFium worker must match the identity embedded in the build.' }
$pdfium = Join-Path $output 'pdfium-input'
New-Item -ItemType Directory -Path $pdfium | Out-Null
Copy-Item -LiteralPath (Join-Path $assets 'pdfium.dll'), (Join-Path $assets 'pseudocraft-pdfium-worker.exe') -Destination $pdfium
Copy-Item -LiteralPath (Join-Path $BaselineApplication 'licenses/pdfium') -Destination (Join-Path $pdfium 'licenses') -Recurse
$assemble = @{
    Executable = $Executable
    RuntimeDirectory = $assets
    Destination = $stage
    PrerequisiteChecker = $checker
    PdfiumDirectory = $pdfium
    NoticeDirectory = $notices
}
& "$root/tools/m3b/assemble-experimental.ps1" @assemble
& "$root/tools/m3b/inspect-windows-imports.ps1" -Stage $stage -Evidence (Join-Path $output 'windows-pe-imports.json') -Dumpbin $Dumpbin
& "$root/tools/m3b/pack-windows-portable.ps1" -Stage $stage -Portable $zip -Readme $readme

$expected = [Collections.Generic.Dictionary[string,string]]::new([StringComparer]::Ordinal)
$expected.Add('PseudoCraft.exe', $checker)
$expected.Add('LISEZ-MOI-READ-ME.md', $readme)
foreach ($file in Get-ChildItem -LiteralPath $stage -File -Recurse) {
    $leaf = [IO.Path]::GetRelativePath($stage, $file.FullName).Replace('\', '/')
    if ($leaf -match '(?i)\.(gguf|onnx|pcncap|sqlite3|csv)$|qwen-cuda|onnxruntime_providers_cuda|(^|/)(nvcuda|cudart|cublas|cufft|cudnn|nvrtc)[^/]*\.dll$') {
        throw "Unexpected model, local data or accelerator artifact: $leaf"
    }
    $expected.Add("_application/$leaf", $file.FullName)
}
$result = [IO.Compression.ZipFile]::OpenRead($zip)
try {
    foreach ($entry in $result.Entries) {
        $name = $entry.FullName.Replace('\', '/')
        if ($name.EndsWith('/')) { continue }
        if (!$expected.ContainsKey($name)) { throw "Unexpected or duplicate entry: $name" }
        $stream = $entry.Open()
        try {
            if ((Get-FileHash -InputStream $stream).Hash -cne (Get-FileHash -LiteralPath $expected[$name]).Hash) {
                throw "Packaged content differs from staging: $name"
            }
        } finally { $stream.Dispose() }
        [void]$expected.Remove($name)
    }
    if ($expected.Count) { throw 'The portable ZIP is missing files.' }
} finally { $result.Dispose() }
"ZIP SHA-256: $((Get-FileHash -LiteralPath $zip).Hash.ToLowerInvariant())"
