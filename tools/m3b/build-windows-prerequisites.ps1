param(
    [Parameter(Mandatory = $true)][string] $Destination,
    [string] $Csc = (Join-Path ([Environment]::GetFolderPath('Windows')) 'Microsoft.NET/Framework64/v4.0.30319/csc.exe'),
    [string] $CrtDirectory
)
$ErrorActionPreference = 'Stop'
# The diagnostic is compiled using the inbox .NET Framework compiler.
# It does not import the VC Redistributable or WebView2.
if (!$CrtDirectory) {
    # Keep the existing windows-2022 CI runner discovery.
    $vswhere = Join-Path ${env:ProgramFiles(x86)} 'Microsoft Visual Studio/Installer/vswhere.exe'
    $vs = & $vswhere -latest -products '*' -version '[17.0,18.0)' -property installationPath
    if (!$vs) { throw 'Cannot identify Visual Studio for the minimum CRT version.' }
    $CrtDirectory = Get-ChildItem -LiteralPath (Join-Path $vs 'VC/Redist/MSVC') -Directory |
        Where-Object Name -Match '^\d+(\.\d+)+$' |
        Sort-Object { [version]$_.Name } -Descending |
        ForEach-Object { Join-Path $_.FullName 'x64/Microsoft.VC143.CRT' } |
        Where-Object { Test-Path -LiteralPath $_ -PathType Container } |
        Select-Object -First 1
    if (!$CrtDirectory) { throw 'Missing compiler-associated VC143 version data.' }
}

$versions = @{}
foreach ($name in 'msvcp140.dll', 'msvcp140_1.dll', 'vcruntime140.dll', 'vcruntime140_1.dll') {
    $file = Get-Item -LiteralPath (Join-Path $CrtDirectory $name)
    $info = $file.VersionInfo
    if ($info.FileMajorPart -ne 14 -or $info.FileMinorPart -le 0) { throw "Invalid VC143 version: $name" }
    $versions[$name] = [version]::new($info.FileMajorPart, $info.FileMinorPart, $info.FileBuildPart, $info.FilePrivatePart)
}
# Only version metadata is consumed here, never a copy of the CRT.
$floor = ($versions.Values | Sort-Object -Descending | Select-Object -First 1).ToString()
$webviewSdk = '1.0.3650.58' # Microsoft SDK used by locked webview2-com-sys 0.38.2.
$dest = (New-Item -ItemType Directory -Force -Path $Destination).FullName
$sources = Join-Path $PSScriptRoot 'windows-prerequisites'
$pins = Join-Path $dest 'BuildPins.cs'
@"
internal static class BuildPins {
    internal const string MinimumCrt = "$floor";
    internal const string MinimumWebView2 = "$webviewSdk";
}
"@ | Set-Content -LiteralPath $pins -Encoding utf8
$refs = @('/nologo', '/platform:x64', '/optimize+', '/codepage:65001',
          '/reference:System.Windows.Forms.dll', '/reference:System.Drawing.dll')
$program = Join-Path $sources 'Program.cs'
$update = Join-Path $sources 'Update.cs'
$tests = Join-Path $sources 'Tests.cs'
$swapTests = Join-Path $sources 'SwapTests.cs'
$launcher = Join-Path $dest 'PseudoCraft-Prerequisites.exe'
$testExe = Join-Path $dest 'PrerequisiteTests.exe'
& $csc @refs '/target:winexe' "/out:$launcher" $pins $program $update
if ($LASTEXITCODE -ne 0) { throw 'The Windows prerequisite diagnostic did not compile.' }
& $csc @refs '/target:exe' '/main:PseudoCraft.Prerequisites.Tests' "/out:$testExe" $pins $program $update $tests $swapTests
if ($LASTEXITCODE -ne 0) { throw 'The Windows prerequisite tests did not compile.' }
& $testExe
if ($LASTEXITCODE -ne 0) { throw 'The Windows prerequisite tests failed.' }
$probe = Start-Process -FilePath $launcher -ArgumentList '--probe' -PassThru -Wait
if ($probe.ExitCode -notin 0, 3) { throw "Actual Windows prerequisite check failed unexpectedly: $($probe.ExitCode)" }
[ordered]@{
    crt_floor = $floor
    webview2_sdk_floor = $webviewSdk
    actual_runner_probe = $probe.ExitCode
    simulated_prerequisite_tests = 'passed'
} | ConvertTo-Json | Set-Content -LiteralPath (Join-Path $dest 'prerequisite-verification.json') -Encoding utf8
Write-Output "Windows diagnostic tested; actual runner check: $($probe.ExitCode); system CRT floor: $floor; WebView2 SDK floor: $webviewSdk."
