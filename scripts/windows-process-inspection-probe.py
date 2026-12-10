"""Independent Windows proof for present, absent, and failed PID inspection."""
from pathlib import Path
import os
import shutil
import subprocess
import tempfile

OLD = "Get-Process -Name ([IO.Path]::GetFileNameWithoutExtension($env:PSEUDOCRAFT_TEST_EXACT_EXE)) -ErrorAction SilentlyContinue | Where-Object Path -eq $env:PSEUDOCRAFT_TEST_EXACT_EXE | Select-Object -ExpandProperty Id"
CANDIDATE = r"""
$ErrorActionPreference = 'Stop'
$target = $env:PSEUDOCRAFT_TEST_EXACT_EXE
if ([string]::IsNullOrWhiteSpace($target) -or ![IO.Path]::IsPathRooted($target) -or
    ![IO.File]::Exists($target)) { throw 'Exact executable is unavailable for inspection' }
$name = [IO.Path]::GetFileNameWithoutExtension($target)
foreach ($p in [Diagnostics.Process]::GetProcessesByName($name)) {
    try {
        try {
            $actual = $p.MainModule.FileName
        } catch {
            if ($p.HasExited) { continue }
            throw
        }
        if ([string]::IsNullOrWhiteSpace($actual)) {
            if ($p.HasExited) { continue }
            throw 'Live process executable path cannot be inspected'
        }
        if ($actual -ieq $target) { $p.Id }
    } finally { $p.Dispose() }
}
"""


def inspect(exe, script):
    return subprocess.run(
        ["powershell.exe", "-NoProfile", "-Command", script], capture_output=True, timeout=15,
        env={**os.environ, "PSEUDOCRAFT_TEST_EXACT_EXE": str(exe)}, check=False,
    )


def ids(result):
    result.check_returncode()
    return {int(line) for line in result.stdout.splitlines() if line.strip()}


def emit(label, result):
    print(f"{label}: exit={result.returncode} outputs={len(result.stdout.splitlines())}", flush=True)


with tempfile.TemporaryDirectory(prefix="pc-process-proof-", dir=os.environ["RUNNER_TEMP"]) as folder:
    work = Path(folder).resolve()
    exe = work / (work.name + ".exe")
    shutil.copyfile(Path(os.environ["SystemRoot"]) / "System32/ping.exe", exe)
    witness = subprocess.Popen([str(exe), "-t", "127.0.0.1"], stdout=subprocess.DEVNULL,
                               stderr=subprocess.DEVNULL, creationflags=subprocess.CREATE_NO_WINDOW)
    try:
        assert witness.poll() is None, "witness exited before probing"
        old_present = inspect(exe, OLD)
        emit("old/present", old_present)
        assert ids(old_present) == {witness.pid}, "old/present did not return exact witness PID"
        present = inspect(exe, CANDIDATE)
        emit("candidate/present", present)
        assert ids(present) == {witness.pid} and witness.poll() is None
    finally:
        if witness.poll() is None:
            witness.terminate()
        witness.wait(timeout=10)
    old_absent = inspect(exe, OLD)
    emit("old/absent", old_absent)
    assert old_absent.returncode != 0 and not old_absent.stdout.strip(), "old absence hypothesis not reproduced"
    absent = inspect(exe, CANDIDATE)
    emit("candidate/absent", absent)
    assert ids(absent) == set(), "candidate did not report genuine absence"
    invalid = inspect(work / "missing-inspection-target.exe", CANDIDATE)
    emit("candidate/invalid-inspection", invalid)
    try:
        ids(invalid)
    except subprocess.CalledProcessError:
        pass
    else:
        raise AssertionError("inspection failure was treated like genuine absence")
    print("PASS present, absent, and failed inspection are distinct", flush=True)
