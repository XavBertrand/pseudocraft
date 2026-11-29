param(
    [Parameter(Mandatory = $true)][string] $Executable,
    [Parameter(Mandatory = $true)][string] $Csv,
    [ValidateRange(100, 5000)][int] $IntervalMs = 250
)
$ErrorActionPreference = 'Stop'
$exe = Get-Item -LiteralPath $Executable
if ($exe.VersionInfo.ProductName -notlike 'PseudoCraft TXT*') { throw 'Expected the experimental executable.' }
if (Test-Path -LiteralPath $Csv) { throw 'Choose a new CSV path.' }
$timer = [Diagnostics.Stopwatch]::StartNew()
$self = Start-Process -FilePath $exe.FullName -WorkingDirectory $exe.DirectoryName -PassThru
$firstWindow = $null
$peakWorkingSet = [long]0
$peakPrivate = [long]0
Write-Host "Started PID $($self.Id) at $([DateTimeOffset]::Now.ToString('o')). Use synthetic inputs only."

while (!$self.HasExited) {
    $elapsed = $timer.ElapsedMilliseconds
    $self.Refresh()
    if ($null -eq $firstWindow -and $self.MainWindowHandle -ne 0) { $firstWindow = $elapsed }
    $tree = Get-CimInstance Win32_Process -Property ProcessId,ParentProcessId,Name
    $ids = New-Object 'System.Collections.Generic.HashSet[int]'
    [void]$ids.Add($self.Id)
    do {
        $before = $ids.Count
        foreach ($row in $tree) {
            if ($ids.Contains([int]$row.ParentProcessId)) { [void]$ids.Add([int]$row.ProcessId) }
        }
    } while ($ids.Count -ne $before)

    $processes = Get-Process -Id @($ids) -ErrorAction SilentlyContinue
    $workingSet = [long](($processes | Measure-Object WorkingSet64 -Sum).Sum)
    $private = [long](($processes | Measure-Object PrivateMemorySize64 -Sum).Sum)
    $peakWorkingSet = [Math]::Max($peakWorkingSet, $workingSet)
    $peakPrivate = [Math]::Max($peakPrivate, $private)
    [pscustomobject]@{
        elapsed_ms = $elapsed
        process_count = @($processes).Count
        webview2_count = @($processes | Where-Object ProcessName -eq 'msedgewebview2').Count
        working_set_bytes = $workingSet
        private_bytes = $private
    } | Export-Csv -LiteralPath $Csv -NoTypeInformation -Append
    Start-Sleep -Milliseconds $IntervalMs
}
Write-Host "First main window: $firstWindow ms. Peak sampled working set: $peakWorkingSet B. Peak sampled private bytes: $peakPrivate B."
