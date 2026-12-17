"""Probe the synthetic Save guard using the exact Windows PowerShell child launcher."""
import hashlib
import os
from pathlib import Path
import subprocess
import tempfile


def main():
    if os.name != "nt":
        raise SystemExit("Native Save preflight requires Windows.")
    here = Path(__file__).resolve().parent
    original = (here / "../../crates/anonym-service/tests/fixtures/ocr-review/printed.pdf").read_bytes()
    if hashlib.sha256(original).hexdigest() != "c22ae01cab3a79737a8b9c87f15d6166badb2ac2ae697dfe9dddeaaaa858df33":
        raise SystemExit("Native Save preflight fixture differs from the synthetic pin.")
    with tempfile.TemporaryDirectory(prefix="pc-save-preflight-") as directory:
        root = Path(directory).resolve()
        work = root / "synthetic path with spaces [1]"
        work.mkdir()
        pdf = work / "synthetic-webview.pdf"
        dest = work / "synthetic-new.anon.md"
        app_placeholder = work / "PseudoCraft-TXT-EXPERIMENTAL.exe"
        invocation = [
            "powershell.exe", "-NoProfile", "-NonInteractive", "-STA", "-File",
            str(here / "native-dialog.ps1"),
            "-Application", str(app_placeholder),
            "-Title", "Enregistrer le document pseudonymisé / Save pseudonymized document",
        ]

        failures = []

        def run(case, path, expected, marker):
            process = subprocess.run(
                [*invocation, "-Path", str(path), "-Mode", "Save", "-ValidateOnly"],
                stderr=subprocess.DEVNULL, stdout=subprocess.PIPE, timeout=15, check=False,
            )
            output = process.stdout.decode("ascii", errors="replace")
            print(f"Native Save preflight: {case} status={process.returncode} expected={expected}", flush=True)
            for line in output.splitlines():
                if line.startswith("Native picker: "):
                    print(line, flush=True)
            if process.returncode != expected or marker not in output:
                failures.append(case)

        dest_rejected = "rejected non-synthetic or existing Save destination"
        pdf_rejected = "rejected missing or unverified synthetic PDF"
        run("missing fixture", dest, 4, pdf_rejected)
        pdf.write_bytes(original + b"\n% synthetic tamper\n")
        run("modified fixture", dest, 4, pdf_rejected)
        pdf.write_bytes(original)
        run("valid empty destination", dest, 0, "synthetic Save target and source verified")
        run("forbidden filename", work / "other.anon.md", 4, dest_rejected)
        dest.write_text("synthetic existing output", encoding="ascii")
        run("existing destination", dest, 4, dest_rejected)
        if dest.read_bytes() != b"synthetic existing output":
            failures.append("existing file mutation")
        if failures:
            raise SystemExit("Native Save preflight failed: " + ", ".join(failures))


if __name__ == "__main__":
    main()
