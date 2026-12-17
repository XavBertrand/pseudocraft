param([Parameter(Mandatory)][string]$Spec)
Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'
$directory = Split-Path -Parent $Spec
$record = Join-Path $directory 'completed.json'
$d = [ordered]@{
    spec_read = $false; same_sid = $false; administrator = $null
    integrity = 'unavailable'; uac = 'unavailable'; same_profile = $false
    profile_readable = $false; files = $false; python = 'not_attempted'; exit_code = 1
}
try {
    $enabled = Get-ItemPropertyValue 'HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\Policies\System' -Name EnableLUA
    $d.uac = switch ($enabled) { 0 {'disabled'} 1 {'enabled'} default {'unknown'} }
} catch {}
try {
    $specification = Get-Content -LiteralPath $Spec -Raw -Encoding UTF8 | ConvertFrom-Json
    $d.spec_read = $true
    $identity = [Security.Principal.WindowsIdentity]::GetCurrent()
    $principal = [Security.Principal.WindowsPrincipal]::new($identity)
    $d.same_sid = $identity.User.Value -eq $specification.user_sid
    $d.administrator = $principal.IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)
    $groups = & "$env:SystemRoot/System32/whoami.exe" /groups /fo csv /nh
    if ($LASTEXITCODE -eq 0) {
        $labels = [regex]::Matches(($groups -join [Environment]::NewLine), '"S-1-16-(\d+)"')
        if ($labels.Count -eq 1) {
            $d.integrity = switch ($labels[0].Groups[1].Value) {
                '4096' {'low'} '8192' {'medium'} '8448' {'medium_plus'} '12288' {'high'} '16384' {'system'} default {'other'}
            }
        }
    }
    $profile = [Environment]::GetFolderPath('UserProfile')
    $d.profile_readable = [IO.Path]::IsPathRooted($profile) -and (Test-Path -LiteralPath $profile -PathType Container)
    if ($d.same_sid -and $d.profile_readable -and $profile -ieq $env:USERPROFILE -and
        (Test-Path -LiteralPath ("Registry::HKEY_USERS\" + $identity.User.Value)) -and
        $specification.profile_proof -cmatch '^pc-cache-[0-9a-f]{32}$' -and
        $specification.phase -cin @('cold','offline')) {
        $proof = Join-Path $profile $specification.profile_proof
        if ($specification.phase -ceq 'cold') {
            $handle = [IO.File]::Open($proof, [IO.FileMode]::CreateNew, [IO.FileAccess]::Write)
            try {
                $marker = [Text.Encoding]::ASCII.GetBytes($specification.profile_proof)
                $handle.Write($marker, 0, $marker.Length)
            } finally { $handle.Dispose() }
        }
        $d.same_profile = [IO.File]::ReadAllText($proof, [Text.Encoding]::ASCII) -ceq $specification.profile_proof
    }
    $d.files = $true
    foreach ($path in @($specification.python, $specification.arguments[1], $specification.application, $specification.driver)) {
        if (!(Test-Path -LiteralPath $path -PathType Leaf)) { $d.files = $false; break }
        try { $access = [IO.File]::OpenRead($path); $access.Dispose() } catch { $d.files = $false; break }
    }
    if ($d.spec_read -and $d.same_sid -and $d.administrator -eq $false -and $d.integrity -ceq 'medium' -and
        $d.same_profile -and $d.profile_readable -and $d.files -and $d.uac -ceq 'enabled') {
        # The elevated caller has checked that this is a hosted, disposable runner.
        $env:GITHUB_ACTIONS = 'true'
        $env:RUNNER_ENVIRONMENT = 'github-hosted'
        $env:PSEUDOCRAFT_CACHE_REQUIRE_MEDIUM = '1'
        $models = Join-Path $profile '.pseudocraft/models'
        foreach ($path in @((Split-Path -Parent $models), $models)) {
            if ((Test-Path -LiteralPath $path) -and
                (((Get-Item -LiteralPath $path).Attributes -band [IO.FileAttributes]::ReparsePoint) -ne 0)) {
                throw 'The target cache path is redirected.'
            }
        }
        $arguments = @($specification.arguments | ForEach-Object { [string]$_ }) + @('--models', $models)
        $out = Join-Path $directory 'probe.log'
        $err = Join-Path $directory 'probe-errors.log'
        $d.python = 'launch_failed'
        # Keep the native process handle. Windows PowerShell can return a null
        # ExitCode from Start-Process -PassThru with redirected streams.
        $launch = [Diagnostics.ProcessStartInfo]::new()
        $launch.FileName = [string]$specification.python
        $launch.Arguments = ($arguments | ForEach-Object {
            if ($_ -match '["\r\n]' -or $_.EndsWith('\')) { throw 'Invalid probe argument.' }
            '"' + $_ + '"'
        }) -join ' '
        $launch.WorkingDirectory = $directory
        $launch.UseShellExecute = $false
        $launch.CreateNoWindow = $true
        $launch.RedirectStandardOutput = $true
        $launch.RedirectStandardError = $true
        $stdout = [IO.File]::Open($out, [IO.FileMode]::CreateNew, [IO.FileAccess]::Write)
        try {
            $stderr = [IO.File]::Open($err, [IO.FileMode]::CreateNew, [IO.FileAccess]::Write)
            try {
                $process = [Diagnostics.Process]::Start($launch)
                try {
                    $d.python = 'launched'
                    $drain = @($process.StandardOutput.BaseStream.CopyToAsync($stdout),
                               $process.StandardError.BaseStream.CopyToAsync($stderr))
                    if (!$process.WaitForExit(3000000)) {
                        $process.Kill()
                        $d.python = 'timeout'
                        [void]$process.WaitForExit(10000)
                    }
                    if ($process.HasExited) {
                        if (![Threading.Tasks.Task]::WaitAll([Threading.Tasks.Task[]]$drain, 10000)) {
                            throw 'Probe log drain timeout.'
                        }
                        if ($d.python -ceq 'launched') {
                            $status = $process.ExitCode
                            if ($status -isnot [int]) { throw 'Missing probe exit code.' }
                            $d.exit_code = $status
                        }
                    }
                } finally { $process.Dispose() }
            } finally { $stderr.Dispose() }
        } finally { $stdout.Dispose() }
    }
} catch {
    # Persist only the completed structured stages, never exception or machine paths.
} finally {
    $d | ConvertTo-Json -Compress |
        Set-Content -LiteralPath (Join-Path $directory 'completed.tmp') -Encoding ascii
    Move-Item -LiteralPath (Join-Path $directory 'completed.tmp') -Destination $record
}
exit $d.exit_code
