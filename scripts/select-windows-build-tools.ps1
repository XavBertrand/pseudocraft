$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $false

function Get-VersionDirectories([string] $Path, [string] $Pattern = '^\d+(\.\d+)+$') {
    if (Test-Path -LiteralPath $Path -PathType Container) {
        Get-ChildItem -LiteralPath $Path -Directory |
            Where-Object Name -Match $Pattern |
            Sort-Object { [version]$_.Name } -Descending
    }
}

function Test-ToolFiles([string] $Directory, [string[]] $Files) {
    foreach ($file in $Files) {
        if (!(Test-Path -LiteralPath (Join-Path $Directory $file) -PathType Leaf)) { return $false }
    }
    return $true
}

$vswhere = Join-Path ${env:ProgramFiles(x86)} 'Microsoft Visual Studio/Installer/vswhere.exe'
if (!(Test-Path -LiteralPath $vswhere -PathType Leaf)) {
    throw 'vswhere.exe introuvable. Vérifiez Visual Studio Installer pour détecter les installations C++.'
}
$inventory = & $vswhere -products '*' -format json
if ($LASTEXITCODE -ne 0) { throw "Échec de l’inventaire Visual Studio par vswhere (code $LASTEXITCODE)." }
$instances = $inventory | ConvertFrom-Json
if (!$instances) { throw 'Aucune installation Visual Studio détectée par vswhere.' }

$csc = Join-Path $env:SystemRoot 'Microsoft.NET/Framework64/v4.0.30319/csc.exe'
$missing = @()
if (!(Test-Path -LiteralPath $csc -PathType Leaf)) {
    $missing += "Compilateur .NET Framework x64 du lanceur introuvable ($csc)."
}

$sdkRoots = @(
    foreach ($key in 'HKLM:\SOFTWARE\WOW6432Node', 'HKCU:\SOFTWARE\WOW6432Node', 'HKLM:\SOFTWARE', 'HKCU:\SOFTWARE') {
        (Get-ItemProperty "$key\Microsoft\Microsoft SDKs\Windows\v10.0" -Name InstallationFolder -ErrorAction SilentlyContinue).InstallationFolder
        (Get-ItemProperty "$key\Microsoft\Windows Kits\Installed Roots" -Name KitsRoot10 -ErrorAction SilentlyContinue).KitsRoot10
    }
) | Where-Object { $_ } | Select-Object -Unique
$sdk = $null
foreach ($kits in $sdkRoots) {
    $sdk = Get-VersionDirectories (Join-Path $kits 'bin') '^10\.0\.\d+\.\d+$' |
        Where-Object {
            $version = $_.Name
            (Test-ToolFiles $_.FullName @('x64/rc.exe', 'x64/mt.exe')) -and
                (Test-ToolFiles $kits @(
                    "Lib/$version/um/x64/kernel32.lib", "Lib/$version/ucrt/x64/ucrt.lib",
                    "Include/$version/um/Windows.h", "Include/$version/ucrt/corecrt.h"
                ))
        } | Select-Object -First 1
    if ($sdk) { break }
}
if (!$sdk) {
    $location = if ($sdkRoots) { " (emplacements enregistrés : $($sdkRoots -join ', '))" } else { '' }
    $missing += "SDK Windows incomplet ou absent${location}. Une même version doit fournir les outils, en-têtes et bibliothèques x64."
}

$selected = $null
$crtFiles = @('msvcp140.dll', 'msvcp140_1.dll', 'vcruntime140.dll', 'vcruntime140_1.dll')
foreach ($vs in ($instances | Sort-Object { [version]$_.installationVersion } -Descending)) {
    $path = $vs.installationPath
    $label = "$($vs.displayName) $($vs.installationVersion)"
    # MSVC v143 spans 14.30–14.44. The default compiler in VS 2026 can be newer.
    $toolset = Get-VersionDirectories (Join-Path $path 'VC/Tools/MSVC') '^14\.(3\d|4[0-4])\.\d+$' |
        Where-Object {
            Test-ToolFiles $_.FullName @(
                'bin/Hostx64/x64/cl.exe', 'bin/Hostx64/x64/link.exe', 'bin/Hostx64/x64/dumpbin.exe',
                'bin/Hostx64/x86/cl.exe', 'bin/Hostx64/x86/link.exe',
                'include/vcruntime.h', 'lib/x64/libcmt.lib', 'lib/x86/libcmt.lib'
            )
        } | Select-Object -First 1
    if (!$toolset -or !(Test-ToolFiles $path @('VC/Auxiliary/Build/vcvarsall.bat'))) {
        Write-Host "${label} ($path) — outils MSVC v143 x64/x86 absents ou incomplets. Vérifiez le composant MSVC v143 x64/x86 dans Visual Studio Installer."
        continue
    }

    $crt = Get-VersionDirectories (Join-Path $path 'VC/Redist/MSVC') |
        ForEach-Object { Join-Path $_.FullName 'x64/Microsoft.VC143.CRT' } |
        Where-Object { Test-ToolFiles $_ $crtFiles } |
        Select-Object -First 1
    if (!$crt) {
        Write-Host "${label} ($path) — métadonnées des DLL VC143 x64 requises par le lanceur absentes ou incomplètes."
        continue
    }
    $selected = $vs
    Write-Host "Installation détectée avec MSVC v143 x64/x86 $($toolset.Name) — ${label} ($path)."
    break
}
if (!$selected) { $missing += 'Aucune installation ne fournit les outils et composants VC143 vérifiés ci-dessus.' }
if ($missing.Count) { throw ($missing -join ' ') }

# Let the unchanged Cargo and Tauri commands inherit the selected VC and SDK environment.
Push-Location -LiteralPath (Join-Path $selected.installationPath 'VC/Auxiliary/Build')
try {
    $settings = & $env:ComSpec /d /c "call .\vcvarsall.bat x64 $($sdk.Name) -vcvars_ver=$($toolset.Name) && set"
    if ($LASTEXITCODE -ne 0) {
        throw "Échec de vcvarsall pour $($selected.displayName) (code $LASTEXITCODE). $($settings -join ' ')"
    }
} finally { Pop-Location }
foreach ($line in $settings) {
    if ($line -match '^([^=]+)=(.*)$') {
        [Environment]::SetEnvironmentVariable($Matches[1], $Matches[2], 'Process')
    }
}
$bin = Join-Path $toolset.FullName 'bin/Hostx64/x64'
$expectedTools = @{
    'cl.exe' = Join-Path $bin 'cl.exe'
    'link.exe' = Join-Path $bin 'link.exe'
    'rc.exe' = Join-Path $sdk.FullName 'x64/rc.exe'
}
foreach ($tool in $expectedTools.Keys) {
    $command = Get-Command $tool -CommandType Application -ErrorAction SilentlyContinue | Select-Object -First 1
    if (!$command) { throw "Outil absent du PATH initialisé : $tool." }
    if ([IO.Path]::GetFullPath($command.Source) -ne [IO.Path]::GetFullPath($expectedTools[$tool])) {
        throw "Outil attendu : $($expectedTools[$tool]). Outil trouvé : $($command.Source)."
    }
}
if (([string]$env:WindowsSDKVersion).TrimEnd('\') -ne $sdk.Name) {
    throw "L’environnement initialisé ne sélectionne pas le SDK Windows $($sdk.Name)."
}

$msvcRoot = $toolset.FullName.TrimEnd('\') + '\'
if (([string]$env:VCToolsInstallDir).TrimEnd('\') + '\' -ne $msvcRoot) {
    throw "Le répertoire VCToolsInstallDir ne correspond pas au toolset MSVC sélectionné : $msvcRoot."
}
foreach ($entry in @{ INCLUDE = 'include'; LIB = 'lib\x64' }.GetEnumerator()) {
    $paths = [Environment]::GetEnvironmentVariable($entry.Key, 'Process') -split ';' |
        Where-Object { $_ } | ForEach-Object { $_.TrimEnd('\') }
    $expected = Join-Path $msvcRoot $entry.Value
    $otherToolsets = $paths | Where-Object {
        $_ -match '[\\/]VC[\\/]Tools[\\/]MSVC[\\/]' -and
            !$_.StartsWith($msvcRoot, [StringComparison]::OrdinalIgnoreCase)
    }
    if ($expected -notin $paths -or $otherToolsets) {
        throw "La variable $($entry.Key) doit utiliser le toolset MSVC sélectionné : $expected."
    }
    Write-Host "MSVC $($entry.Key) — $expected"
}

Write-Host "Prérequis Windows vérifiés — SDK $($sdk.Name) ($kits), .NET Framework x64 csc.exe ($csc), métadonnées VC143 ($crt)."
[pscustomobject]@{
    Csc = $csc
    CrtDirectory = $crt
    Dumpbin = Join-Path $bin 'dumpbin.exe'
    Compiler = $expectedTools['cl.exe']
    Linker = $expectedTools['link.exe']
}
