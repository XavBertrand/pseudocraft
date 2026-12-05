param(
    [Parameter(Mandatory = $true)][string] $Stage,
    [Parameter(Mandatory = $true)][string] $Portable,
    [Parameter(Mandatory = $true)][string] $Setup,
    [Parameter(Mandatory = $true)][string] $PrerequisiteEvidence,
    [Parameter(Mandatory = $true)][string] $Evidence
)
$ErrorActionPreference = 'Stop'
$root = Join-Path ([IO.Path]::GetTempPath()) "pseudocraft-notice-audit-$([Guid]::NewGuid().ToString('N'))"
$sevenZip = Join-Path $env:ProgramFiles '7-Zip/7z.exe'
if (!(Test-Path -LiteralPath $sevenZip -PathType Leaf)) { throw '7-Zip is required to inspect NSIS without executing it.' }

function License-Hashes([string] $Dir) {
    $base = (Get-Item -LiteralPath $Dir).FullName
    $map = @{}
    foreach ($file in (Get-ChildItem -LiteralPath (Join-Path $base 'licenses') -Recurse -File)) {
        $relative = [IO.Path]::GetRelativePath($base, $file.FullName).Replace([char]92, [char]47)
        $map.Add($relative, (Get-FileHash -LiteralPath $file.FullName -Algorithm SHA256).Hash)
    }
    foreach ($name in 'assets/LICENSE', 'assets/ThirdPartyNotices.txt') {
        $map.Add($name, (Get-FileHash -LiteralPath (Join-Path $base $name) -Algorithm SHA256).Hash)
    }
    return $map
}

try {
    $zipOut = Join-Path $root 'portable'
    $nsisOut = Join-Path $root 'setup'
    New-Item -ItemType Directory -Path $root | Out-Null
    Expand-Archive -LiteralPath $Portable -DestinationPath $zipOut
    & $sevenZip x '-tNsis' "-o$nsisOut" -y $Setup | Out-Null
    if ($LASTEXITCODE -ne 0) { throw 'Unable to inspect NSIS payload.' }
    # Log actual inner file sizes even if a subsequent verification fails.
    $portableBytes = (Get-Item -LiteralPath $Portable).Length
    $setupBytes = (Get-Item -LiteralPath $Setup).Length
    Write-Output "Generated package sizes: Portable $portableBytes bytes; Setup $setupBytes bytes."
    $nsisHome = Join-Path ${env:ProgramFiles(x86)} 'NSIS'
    $nsisCompiler = Join-Path $nsisHome 'makensis.exe'
    if (!(Test-Path -LiteralPath $nsisCompiler -PathType Leaf)) { throw 'Expected NSIS 3.10 install on the runner; recheck source and notices.' }
    $nsisVersion = (& $nsisCompiler /VERSION | Out-String).Trim()
    if ($LASTEXITCODE -ne 0 -or $nsisVersion -notmatch '^v?3\.10
    $portableApp = Join-Path $zipOut '_application'
    $portableHashes = License-Hashes $portableApp
    $setupHashes = License-Hashes $nsisOut
    foreach ($actual in $portableHashes, $setupHashes) {
        if ($actual.Count -ne $expected.Count) { throw 'Packaged notice count differs from staging.' }
        foreach ($name in $expected.Keys) {
            if ($actual[$name] -ne $expected[$name]) { throw "Packaged notice missing or different: $name" }
        }
    }
    foreach ($pattern in 'licenses/distribution/rust/hayro-interpret-*/assets/LICENSE_FOXIT',
                         'licenses/distribution/rust/hayro-cmap-*/assets/LICENSE.txt',
                         'licenses/distribution/rust/option-ext-0.2.0/*LICENSE*',
                         'licenses/distribution/sources/option-ext-0.2.0.crate',
                         'licenses/distribution/sources/SOURCES.txt',
                         'licenses/distribution/HAYRO-ASSET-ATTRIBUTION.txt',
                         'licenses/distribution/WINDOWS-NATIVE-SOURCES.md',
                         'licenses/distribution/native/nsis-3.10/upstream/COPYING',
                         'licenses/distribution/native/nsis-tauri-utils-0.6.1/upstream/LICENSE_MIT',
                         'licenses/distribution/WINDOWS-REDISTRIBUTION.md',
                         'licenses/distribution/NSIS-System-x86-MIT.txt',
                         'licenses/distribution/native/webview2-sdk-1.0.3650.58/LICENSE.txt',
                         'licenses/distribution/native/webview2-sdk-1.0.3650.58/NOTICE.txt',
                         'licenses/distribution/index.json') {
        if (!($expected.Keys | Where-Object { $_ -like $pattern })) { throw "Notice not staged: $pattern" }
    }
    foreach ($payload in $zipOut, $nsisOut) {
        $inboxNames = 'msvcp140.dll', 'msvcp140_1.dll', 'vcruntime140.dll', 'vcruntime140_1.dll',
            'MicrosoftEdgeWebView2RuntimeInstaller.exe', 'MicrosoftEdgeWebview2Setup.exe',
            'WebView2Loader.dll', 'msedgewebview2.exe', 'vc_redist.x64.exe'
        $found = @(Get-ChildItem -LiteralPath $payload -Recurse -File |
            Where-Object { $_.Name -in $inboxNames })
        if ($found.Count -ne 0) { throw "Unexpected Microsoft runtime payload: $($found.Name -join ', ')" }
    }
    function Confirm-Staged([string] $Name, [string] $Actual) {
        $reference = Join-Path $Stage $Name
        if ((Get-FileHash -LiteralPath $reference).Hash -cne (Get-FileHash -LiteralPath $Actual).Hash) {
            throw "Packaged file differs from the verified stage: $Name"
        }
    }
    Confirm-Staged 'PseudoCraft-Prerequisites.exe' (Join-Path $zipOut 'PseudoCraft.exe')
    Confirm-Staged 'PseudoCraft-Prerequisites.exe' (Join-Path $nsisOut 'PseudoCraft-Prerequisites.exe')
    Confirm-Staged 'PseudoCraft-Prerequisites.exe' (Join-Path $nsisOut '$PLUGINSDIR/pc-prerequisite-check.exe')
    Confirm-Staged 'PseudoCraft-TXT-EXPERIMENTAL.exe' (Join-Path $portableApp 'PseudoCraft-TXT-EXPERIMENTAL.exe')
    Confirm-Staged 'PseudoCraft-TXT-EXPERIMENTAL.exe' (Join-Path $nsisOut 'pseudocraft.exe')
    foreach ($name in 'assets/onnxruntime.dll', 'assets/onnxruntime_providers_shared.dll',
                      'assets/pdfium.dll', 'assets/pseudocraft-pdfium-worker.exe') {
        Confirm-Staged $name (Join-Path $portableApp $name)
        Confirm-Staged $name (Join-Path $nsisOut $name)
    }
    $probe = Start-Process -FilePath (Join-Path $zipOut 'PseudoCraft.exe') -ArgumentList '--probe' -PassThru -Wait
    $prerequisites = Get-Content -LiteralPath $PrerequisiteEvidence -Raw | ConvertFrom-Json
    if ($probe.ExitCode -ne $prerequisites.actual_runner_probe) {
        throw 'The packaged diagnostic and the tested diagnostic disagree on this runner.'
    }
    # Exercise the generated Setup on the hosted runner without installing
    # either Windows runtime. Different Windows images can yield either result.
    $installPath = Join-Path $root 'install-test'
    $setupPath = (Get-Item -LiteralPath $Setup).FullName
    $setupRun = Start-Process -FilePath $setupPath -ArgumentList "/S /D=$installPath" -PassThru -Wait
    $installed = Join-Path $installPath 'pseudocraft.exe'
    if ($probe.ExitCode -eq 0) {
        try {
            if ($setupRun.ExitCode -ne 0) { throw "Setup failed on a prepared runner: $($setupRun.ExitCode)" }
            Confirm-Staged 'PseudoCraft-TXT-EXPERIMENTAL.exe' $installed
            Confirm-Staged 'PseudoCraft-Prerequisites.exe' (Join-Path $installPath 'PseudoCraft-Prerequisites.exe')
        } finally {
            $uninstall = Join-Path $installPath 'uninstall.exe'
            if (Test-Path -LiteralPath $uninstall -PathType Leaf) {
                Start-Process -FilePath $uninstall -ArgumentList '/S' -Wait
            }
        }
        $setupSmoke = 'installed correctly on the prepared hosted runner'
    } else {
        if ($setupRun.ExitCode -ne $probe.ExitCode -or (Test-Path -LiteralPath $installed)) {
            throw 'The Setup did not fail before installation when a prerequisite was unavailable.'
        }
        $setupSmoke = 'blocked before installing the application on this hosted runner'
    }
    $index = Get-Content -LiteralPath (Join-Path $Stage 'licenses/distribution/index.json') -Raw | ConvertFrom-Json
    $policy = Get-Content -LiteralPath (Join-Path $Stage 'licenses/distribution/windows-redistribution.json') -Raw | ConvertFrom-Json
    $sha = [ordered]@{}
    foreach ($name in ($expected.Keys | Sort-Object)) { $sha[$name] = $expected[$name].ToLowerInvariant() }
    $result = [ordered]@{
        source_commit = $env:GITHUB_SHA
        portable_sha256 = (Get-FileHash -LiteralPath $Portable -Algorithm SHA256).Hash.ToLowerInvariant()
        setup_sha256 = (Get-FileHash -LiteralPath $Setup -Algorithm SHA256).Hash.ToLowerInvariant()
        notice_files_in_each = $expected.Count
        identical_to_staging = $true
        files = $sha
        dependency_records = $index.packages.Count
        without_notice_file = $index.without_notice_file
        portable_bytes = $portableBytes
        setup_bytes = $setupBytes
        nsis_compiler_version = $nsisVersion
        nsis_archive = $nsisArchiveInfo
        nsis_plugins_sha256 = $nsisPlugins
        baseline_portable_bytes = 24110144
        baseline_setup_bytes = 315373094
        microsoft_runtime_payloads = 'absent'
        packaged_prerequisite_probe = $probe.ExitCode
        prerequisite_validation = $prerequisites
        setup_smoke = $setupSmoke
        redistribution = $policy.status
        blockers = $policy.blockers
    }
    $result | ConvertTo-Json -Depth 8 | Set-Content -LiteralPath $Evidence -Encoding utf8
    Write-Output "Verified $($expected.Count) identical notices in both generated Windows payloads."
    Write-Output "Portable: $($result.portable_bytes) bytes (formerly $($result.baseline_portable_bytes)); Setup: $($result.setup_bytes) bytes (formerly $($result.baseline_setup_bytes))."
    Write-Output "Windows public binary redistribution: $($policy.status)"
    if ($env:GITHUB_OUTPUT) {
        $publish = ($policy.status -ceq 'approved' -and @($policy.blockers).Count -eq 0 `
            -and @($index.without_notice_file).Count -eq 0 -and $probe.ExitCode -eq 0)
        "publish=$($publish.ToString().ToLowerInvariant())" | Add-Content -LiteralPath $env:GITHUB_OUTPUT -Encoding utf8
    }
} finally {
    if (Test-Path -LiteralPath $root) { Remove-Item -LiteralPath $root -Recurse -Force }
}
) {
        throw "Unexpected NSIS compiler ($nsisVersion); recheck the corresponding source."
    }
    $nsisLayout = @(& $sevenZip l '-tNsis' -slt $Setup)
    if ($LASTEXITCODE -ne 0) { throw 'Cannot inspect NSIS archive metadata.' }
    $nsisArchiveInfo = @($nsisLayout | Where-Object { $_ -match '^(SubType|Method|Solid) = ' } | Sort-Object -Unique)
    if (!($nsisArchiveInfo -match '^Method = LZMA')) { throw 'Unexpected Setup compression; recheck the corresponding source.' }
    $pluginDir = Join-Path $nsisOut '$PLUGINSDIR'
    $nsisPlugins = [ordered]@{}
    foreach ($dll in (Get-ChildItem -LiteralPath $pluginDir -File -Filter '*.dll')) {
        $hash = (Get-FileHash -LiteralPath $dll.FullName).Hash.ToLowerInvariant()
        if ($dll.Name -in 'System.dll', 'nsDialogs.dll', 'StartMenu.dll') {
            $upstream = Join-Path $nsisHome "Plugins/x86-unicode/$($dll.Name)"
            if ((Get-FileHash -LiteralPath $upstream).Hash.ToLowerInvariant() -cne $hash) { throw "NSIS plugin differs from runner installation: $($dll.Name)" }
        } elseif ($dll.Name -ieq 'nsis_tauri_utils.dll') {
            if ($hash -cne 'fc918620b9b0cf5166bf2d341e961c60a10b27161f668225e6bff41e5371a8b9') {
                throw 'Tauri NSIS plugin differs from the audited release.'
            }
        } else { throw "Unexpected NSIS plugin: $($dll.Name)" }
        $nsisPlugins[$dll.Name] = $hash
    }
    foreach ($plugin in 'System.dll', 'nsDialogs.dll', 'StartMenu.dll', 'nsis_tauri_utils.dll') {
        if (!$nsisPlugins.Contains($plugin)) { throw "Expected NSIS plugin not found: $plugin" }
    }
    $expected = License-Hashes $Stage
    $portableApp = Join-Path $zipOut '_application'
    $portableHashes = License-Hashes $portableApp
    $setupHashes = License-Hashes $nsisOut
    foreach ($actual in $portableHashes, $setupHashes) {
        if ($actual.Count -ne $expected.Count) { throw 'Packaged notice count differs from staging.' }
        foreach ($name in $expected.Keys) {
            if ($actual[$name] -ne $expected[$name]) { throw "Packaged notice missing or different: $name" }
        }
    }
    foreach ($pattern in 'licenses/distribution/rust/hayro-interpret-*/assets/LICENSE_FOXIT',
                         'licenses/distribution/rust/hayro-cmap-*/assets/LICENSE.txt',
                         'licenses/distribution/rust/option-ext-0.2.0/*LICENSE*',
                         'licenses/distribution/sources/option-ext-0.2.0.crate',
                         'licenses/distribution/sources/SOURCES.txt',
                         'licenses/distribution/HAYRO-ASSET-ATTRIBUTION.txt',
                         'licenses/distribution/WINDOWS-NATIVE-SOURCES.md',
                         'licenses/distribution/native/nsis-3.10/upstream/COPYING',
                         'licenses/distribution/native/nsis-tauri-utils-0.6.1/upstream/LICENSE_MIT',
                         'licenses/distribution/WINDOWS-REDISTRIBUTION.md',
                         'licenses/distribution/NSIS-System-x86-MIT.txt',
                         'licenses/distribution/native/webview2-sdk-1.0.3650.58/LICENSE.txt',
                         'licenses/distribution/native/webview2-sdk-1.0.3650.58/NOTICE.txt',
                         'licenses/distribution/index.json') {
        if (!($expected.Keys | Where-Object { $_ -like $pattern })) { throw "Notice not staged: $pattern" }
    }
    foreach ($payload in $zipOut, $nsisOut) {
        $inboxNames = 'msvcp140.dll', 'msvcp140_1.dll', 'vcruntime140.dll', 'vcruntime140_1.dll',
            'MicrosoftEdgeWebView2RuntimeInstaller.exe', 'MicrosoftEdgeWebview2Setup.exe',
            'WebView2Loader.dll', 'msedgewebview2.exe', 'vc_redist.x64.exe'
        $found = @(Get-ChildItem -LiteralPath $payload -Recurse -File |
            Where-Object { $_.Name -in $inboxNames })
        if ($found.Count -ne 0) { throw "Unexpected Microsoft runtime payload: $($found.Name -join ', ')" }
    }
    function Confirm-Staged([string] $Name, [string] $Actual) {
        $reference = Join-Path $Stage $Name
        if ((Get-FileHash -LiteralPath $reference).Hash -cne (Get-FileHash -LiteralPath $Actual).Hash) {
            throw "Packaged file differs from the verified stage: $Name"
        }
    }
    Confirm-Staged 'PseudoCraft-Prerequisites.exe' (Join-Path $zipOut 'PseudoCraft.exe')
    Confirm-Staged 'PseudoCraft-Prerequisites.exe' (Join-Path $nsisOut 'PseudoCraft-Prerequisites.exe')
    Confirm-Staged 'PseudoCraft-Prerequisites.exe' (Join-Path $nsisOut '$PLUGINSDIR/pc-prerequisite-check.exe')
    Confirm-Staged 'PseudoCraft-TXT-EXPERIMENTAL.exe' (Join-Path $portableApp 'PseudoCraft-TXT-EXPERIMENTAL.exe')
    Confirm-Staged 'PseudoCraft-TXT-EXPERIMENTAL.exe' (Join-Path $nsisOut 'pseudocraft.exe')
    foreach ($name in 'assets/onnxruntime.dll', 'assets/onnxruntime_providers_shared.dll',
                      'assets/pdfium.dll', 'assets/pseudocraft-pdfium-worker.exe') {
        Confirm-Staged $name (Join-Path $portableApp $name)
        Confirm-Staged $name (Join-Path $nsisOut $name)
    }
    $probe = Start-Process -FilePath (Join-Path $zipOut 'PseudoCraft.exe') -ArgumentList '--probe' -PassThru -Wait
    $prerequisites = Get-Content -LiteralPath $PrerequisiteEvidence -Raw | ConvertFrom-Json
    if ($probe.ExitCode -ne $prerequisites.actual_runner_probe) {
        throw 'The packaged diagnostic and the tested diagnostic disagree on this runner.'
    }
    # Exercise the generated Setup on the hosted runner without installing
    # either Windows runtime. Different Windows images can yield either result.
    $installPath = Join-Path $root 'install-test'
    $setupPath = (Get-Item -LiteralPath $Setup).FullName
    $setupRun = Start-Process -FilePath $setupPath -ArgumentList "/S /D=$installPath" -PassThru -Wait
    $installed = Join-Path $installPath 'pseudocraft.exe'
    if ($probe.ExitCode -eq 0) {
        try {
            if ($setupRun.ExitCode -ne 0) { throw "Setup failed on a prepared runner: $($setupRun.ExitCode)" }
            Confirm-Staged 'PseudoCraft-TXT-EXPERIMENTAL.exe' $installed
            Confirm-Staged 'PseudoCraft-Prerequisites.exe' (Join-Path $installPath 'PseudoCraft-Prerequisites.exe')
        } finally {
            $uninstall = Join-Path $installPath 'uninstall.exe'
            if (Test-Path -LiteralPath $uninstall -PathType Leaf) {
                Start-Process -FilePath $uninstall -ArgumentList '/S' -Wait
            }
        }
        $setupSmoke = 'installed correctly on the prepared hosted runner'
    } else {
        if ($setupRun.ExitCode -ne $probe.ExitCode -or (Test-Path -LiteralPath $installed)) {
            throw 'The Setup did not fail before installation when a prerequisite was unavailable.'
        }
        $setupSmoke = 'blocked before installing the application on this hosted runner'
    }
    $index = Get-Content -LiteralPath (Join-Path $Stage 'licenses/distribution/index.json') -Raw | ConvertFrom-Json
    $policy = Get-Content -LiteralPath (Join-Path $Stage 'licenses/distribution/windows-redistribution.json') -Raw | ConvertFrom-Json
    $sha = [ordered]@{}
    foreach ($name in ($expected.Keys | Sort-Object)) { $sha[$name] = $expected[$name].ToLowerInvariant() }
    $result = [ordered]@{
        source_commit = $env:GITHUB_SHA
        portable_sha256 = (Get-FileHash -LiteralPath $Portable -Algorithm SHA256).Hash.ToLowerInvariant()
        setup_sha256 = (Get-FileHash -LiteralPath $Setup -Algorithm SHA256).Hash.ToLowerInvariant()
        notice_files_in_each = $expected.Count
        identical_to_staging = $true
        files = $sha
        dependency_records = $index.packages.Count
        without_notice_file = $index.without_notice_file
        portable_bytes = (Get-Item -LiteralPath $Portable).Length
        setup_bytes = (Get-Item -LiteralPath $Setup).Length
        baseline_portable_bytes = 24110144
        baseline_setup_bytes = 315373094
        microsoft_runtime_payloads = 'absent'
        packaged_prerequisite_probe = $probe.ExitCode
        prerequisite_validation = $prerequisites
        setup_smoke = $setupSmoke
        redistribution = $policy.status
        blockers = $policy.blockers
    }
    $result | ConvertTo-Json -Depth 8 | Set-Content -LiteralPath $Evidence -Encoding utf8
    Write-Output "Verified $($expected.Count) identical notices in both generated Windows payloads."
    Write-Output "Portable: $($result.portable_bytes) bytes (formerly $($result.baseline_portable_bytes)); Setup: $($result.setup_bytes) bytes (formerly $($result.baseline_setup_bytes))."
    Write-Output "Windows public binary redistribution: $($policy.status)"
    if ($env:GITHUB_OUTPUT) {
        $publish = ($policy.status -ceq 'approved' -and @($policy.blockers).Count -eq 0 `
            -and @($index.without_notice_file).Count -eq 0 -and $probe.ExitCode -eq 0)
        "publish=$($publish.ToString().ToLowerInvariant())" | Add-Content -LiteralPath $env:GITHUB_OUTPUT -Encoding utf8
    }
} finally {
    if (Test-Path -LiteralPath $root) { Remove-Item -LiteralPath $root -Recurse -Force }
}
