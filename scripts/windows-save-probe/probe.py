"""Run three independent checks of the real native Save, not the application."""
from pathlib import Path
import hashlib
import os
import subprocess
import sys
import tempfile

TITLE = "Enregistrer le document pseudonymisé / Save pseudonymized document"
WITNESS = b"# PseudoCraft synthetic Save witness\n"
PIN = "c22ae01cab3a79737a8b9c87f15d6166badb2ac2ae697dfe9dddeaaaa858df33"


def require(condition, reason):
    if not condition:
        raise RuntimeError(reason)


def run(exe, script, pdf, root, attempt):
    folder = root / f"synthetic path [{attempt}]"
    folder.mkdir()
    target = folder / "synthetic-new.anon.md"
    source = folder / "synthetic-webview.pdf"
    source.write_bytes(pdf)
    app = subprocess.Popen([str(exe), str(target)], stdout=subprocess.PIPE, stderr=subprocess.PIPE)
    try:
        child = subprocess.run([
            "powershell.exe", "-NoProfile", "-NonInteractive", "-STA", "-File", str(script),
            "-Application", str(exe), "-Title", TITLE, "-Path", str(target), "-Mode", "Save",
            "-ExpectedPid", str(app.pid),
        ], stdout=subprocess.PIPE, stderr=subprocess.PIPE, timeout=30, check=False)
        lines = child.stdout.decode("ascii", errors="replace").splitlines()
        for line in lines:
            if line.startswith(("SAVE-PROBE ", "Native picker: ")):
                print(f"[{attempt}] {line}", flush=True)
        require(child.returncode == 0, f"keyboard driver exit {child.returncode}; this attempt did not qualify")
        for marker in ("SAVE-PROBE owner, unique synthetic filename and focus verified",
                       "SAVE-PROBE exact typed destination verified", "SAVE-PROBE original dialog closed"):
            require(lines.count(marker) == 1, f"missing or repeated proof: {marker}")
        appout, apperr = app.communicate(timeout=10)
        if app.returncode != 0:
            for line in apperr.decode("ascii", errors="replace").splitlines():
                if line.startswith("synthetic-save: "):
                    print(f"[{attempt}] {line}", flush=True)
        require(app.returncode == 0, f"fixture exit {app.returncode}, no published witness")
        out = appout.decode("utf-8").splitlines()
        paths = [line.partition("=")[2] for line in out if line.startswith("selected-path=")]
        require(len(paths) == 1 and out.count("witness-written") == 1, "fixture did not report one native Save result")
        chosen = Path(paths[0])
        require(chosen.name == target.name and chosen.resolve(strict=True) == target.resolve(strict=True),
                "returned path differs from the requested absolute destination")
        require(target.is_file() and target.read_bytes() == WITNESS, "witness missing or different")
        require(set(p.name for p in folder.iterdir()) == {source.name, target.name}, "unexpected file in synthetic folder")
        require(source.read_bytes() == pdf, "synthetic PDF changed")
        print(f"[{attempt}] PASS native closure, returned {target.name}, exact witness, source unchanged", flush=True)
    finally:
        if app.poll() is None:
            app.kill()
            app.communicate(timeout=5)


def main():
    require(os.name == "nt" and len(sys.argv) == 2, "usage: Windows probe.py <fixture-executable>")
    exe = Path(sys.argv[1]).resolve(strict=True)
    here = Path(__file__).resolve().parent
    sample = here / "../../crates/anonym-service/tests/fixtures/ocr-review/printed.pdf"
    pdf = sample.read_bytes()
    require(hashlib.sha256(pdf).hexdigest() == PIN, "synthetic PDF checksum differs")
    with tempfile.TemporaryDirectory(prefix="pc-native-save-", dir=os.environ["RUNNER_TEMP"]) as directory:
        root = Path(directory).resolve(strict=True)
        for attempt in range(1, 4):
            run(exe, here / "native-dialog.ps1", pdf, root, attempt)
    print("PASS 3 consecutive isolated native Save attempts", flush=True)


if __name__ == "__main__":
    try:
        main()
    except (RuntimeError, ValueError, OSError, subprocess.SubprocessError) as exc:
        # All files in the probe are synthetic; do not dump child streams or local paths.
        if isinstance(exc, RuntimeError):
            print(f"FAIL: {exc}", file=sys.stderr)
        else:
            print(f"FAIL: {type(exc).__name__}", file=sys.stderr)
        sys.exit(1)
