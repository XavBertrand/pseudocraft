param([Parameter(Mandatory)][string]$Spec)
Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $false
$directory = Split-Path -Parent $Spec
$record = Join-Path $directory 'completed.json'
$code = 1
try {
    $specification = Get-Content -LiteralPath $Spec -Raw | ConvertFrom-Json
    $identity = [Security.Principal.WindowsIdentity]::GetCurrent()
    $principal = [Security.Principal.WindowsPrincipal]::new($identity)
    $groups = & "$env:SystemRoot/System32/whoami.exe" /groups /fo csv /nh
    if ($LASTEXITCODE -ne 0 -or $identity.User.Value -ne $specification.user_sid -or
        $principal.IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator) -or
        !($groups -match '"S-1-16-8192"')) {
        throw 'Cache probe did not start as the same standard-integrity Windows user.'
    }
    # The elevated caller has checked that this is a hosted, disposable runner.
    # Task Scheduler starts a fresh environment. Forward only these two flags.
    $env:GITHUB_ACTIONS = 'true'
    $env:RUNNER_ENVIRONMENT = 'github-hosted'
    $arguments = @($specification.arguments | ForEach-Object { [string]$_ })
    & ([string]$specification.python) @arguments *> (Join-Path $directory 'probe.log')
    $code = $LASTEXITCODE
} catch {
    # Never publish an exception with machine paths or raw driver output.
    'Limited runner bootstrap failed before completing the cache probe.' |
        Set-Content -LiteralPath (Join-Path $directory 'probe.log')
} finally {
    @{ exit_code = $code } | ConvertTo-Json -Compress |
        Set-Content -LiteralPath (Join-Path $directory 'completed.tmp') -Encoding utf8NoBOM
    Move-Item -LiteralPath (Join-Path $directory 'completed.tmp') -Destination $record
}
exit $code
