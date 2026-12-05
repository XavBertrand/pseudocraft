#!/usr/bin/env python3
"""Public analytical fixtures only. Do not pass real PDFs to this development check."""
import argparse
import json
import os
from pathlib import Path
import subprocess
import tempfile


def fixture(pages=1, width=72, height=72, rotate=0):
    """Make a white page with a black lower-left rectangle and classic xref."""
    content = b"q 0 g 0 0 36 36 re f Q\n"
    objs = [
        b"<< /Type /Catalog /Pages 2 0 R >>",
        f"<< /Type /Pages /Count {pages} /Kids [".encode()
        + b" ".join(f"{n} 0 R".encode() for n in range(4, pages + 4))
        + b"] >>",
        f"<< /Length {len(content)} >>\nstream\n".encode() + content + b"endstream",
    ]
    objs += [
        f"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {width} {height}] "
        f"/Rotate {rotate} /Resources << >> /Contents 3 0 R >>".encode()
    ] * pages
    data = b"%PDF-1.4\n%\xc2\xb5\xc2\xb5\n"
    offsets = []
    for i, obj in enumerate(objs, 1):
        offsets.append(len(data))
        data += f"{i} 0 obj\n".encode() + obj + b"\nendobj\n"
    xref = len(data)
    data += f"xref\n0 {len(objs) + 1}\n0000000000 65535 f \n".encode()
    data += b"".join(f"{o:010d} 00000 n \n".encode() for o in offsets)
    return data + f"trailer\n<< /Size {len(objs) + 1} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n".encode()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--worker", type=Path, required=True)
    parser.add_argument("--library", type=Path, required=True)
    opt = parser.parse_args()
    cmd = [str(opt.worker.resolve()), "--library", str(opt.library.resolve())]

    def run(data, *args, base=cmd):
        return subprocess.run(base + list(args), input=data, capture_output=True, timeout=15)

    def rejected(result, code):
        assert result.returncode == 2, result.returncode
        assert not result.stdout
        assert json.loads(result.stderr)["status"] == code

    proof = run(b"", "--self-test", base=cmd[:1])
    windows = os.name == "nt"
    if windows:
        # Windows smoke is not an OS confinement attestation.
        rejected(proof, "unsupported_platform")
        rejected(run(fixture(2), "inspect"), "windows_synthetic_only")
        rejected(run(fixture() + b"\n", "inspect"), "windows_synthetic_only")
    else:
        assert proof.returncode == 0, proof.stderr
        assert json.loads(proof.stdout) == {
            "schema": 1, "status": "sealed", "execve": "EPERM", "execveat": "EPERM",
        }
    page = run(fixture(), "inspect")
    assert page.returncode == 0, page.stderr
    assert json.loads(page.stdout)["pages"] == [{
        "index": 0, "status": "geometry_read", "width_pt": 72.0, "height_pt": 72.0,
        "render_budget_200dpi": True,
    }]
    frame = run(fixture(), "render", "0", "72")
    assert frame.returncode == 0, frame.stderr
    header = b"P5\n72 72\n255\n"
    assert frame.stdout.startswith(header)
    pixels = frame.stdout[len(header):]
    assert len(pixels) == 72 * 72
    assert pixels[0] == 255 and pixels[71 * 72] == 0
    rotated = run(fixture(width=72, height=144, rotate=90), "render", "0", "72")
    assert rotated.returncode == 0, rotated.stderr
    assert rotated.stdout.startswith(b"P5\n144 72\n255\n")
    if not windows:  # Fractional fixture is not allowlisted in the Windows research build.
        for angle in (0, 90, 180, 270):
            fractional = fixture(width=71.0004, height=84.0004, rotate=angle)
            size = (85, 72) if angle in (90, 270) else (72, 85)
            report = run(fractional, "inspect")
            assert report.returncode == 0, report.stderr
            page = json.loads(report.stdout)["pages"][0]
            assert page["width_pt"] % 1 and page["height_pt"] % 1
            frame = run(fractional, "render", "0", "72")
            assert frame.returncode == 0, frame.stderr
            assert frame.stdout.startswith(f"P5\n{size[0]} {size[1]}\n255\n".encode())
    rejected(run(fixture(33), "inspect"), "page_count_limit")
    rejected(run(fixture(width=1200), "render", "0", "200"), "page_geometry_limit")
    rejected(run(b"not PDF", "inspect"), "parse_refused")
    rejected(run(b"x" * (16 * 1024 * 1024 + 1), "inspect"), "input_limit")
    with tempfile.TemporaryDirectory() as tmp:
        wrong = Path(tmp) / ("pdfium.dll" if windows else "wrong.so")
        wrong.write_bytes(b"not a library")
        rejected(run(fixture(), "inspect", base=cmd[:-1] + [str(wrong)]), "library_pin")
    policy = "Windows fixture gate (not OS isolation)" if windows else "Linux exec seal"
    print(f"synthetic smoke: {policy}; parsed, rendered, refused limits and invalid library")


if __name__ == "__main__":
    main()
