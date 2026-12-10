#!/usr/bin/env python3
"""Stage private RTX qualification inputs; never download, install or publish."""
import argparse
from hashlib import file_digest, sha256
import json
from pathlib import Path
import re
import shutil
import struct
import tempfile
import zipfile

AUDIT_SHA256 = "4adf495a7c1b684b9c6b7b0f50d04e0507224c5a8bc803012874c5c20c7e996b"
WORKER = "pseudocraft-qwen-cuda-worker.exe"
SAFE = re.compile(r"[a-zA-Z0-9._-]+", re.ASCII)


def check(path, pin):
    if path.is_symlink() or not path.is_file() or path.stat().st_size != pin["bytes"]:
        raise ValueError(f"{path.name}: size or type mismatch")
    with path.open("rb") as stream:
        if file_digest(stream, "sha256").hexdigest() != pin["sha256"]:
            raise ValueError(f"{path.name}: SHA-256 mismatch")


def check_worker(path):
    with path.open("rb") as stream:
        header = stream.read(64)
        if len(header) != 64 or header[:2] != b"MZ":
            raise ValueError("worker: invalid DOS header")
        offset = struct.unpack_from("<I", header, 60)[0]
        if not 64 <= offset <= path.stat().st_size - 26:
            raise ValueError("worker: invalid PE offset")
        stream.seek(offset)
        pe = stream.read(26)
    if (pe[:6] != b"PE\0\0\x64\x86" or pe[24:26] != b"\x0b\x02"
            or int.from_bytes(pe[22:24], "little") & 0x2000):
        raise ValueError("worker: expected Windows PE x64 executable")


def save(path, data):
    raw = (json.dumps(data, indent=2, sort_keys=True) + "\n").encode()
    path.write_bytes(raw)
    return sha256(raw).hexdigest()


def stage(audit, inputs, worker, worker_pin, worker_commit, out):
    if out.exists() or out.is_symlink():
        raise ValueError("output must be a new directory")
    check(worker, worker_pin)
    check_worker(worker)
    with tempfile.TemporaryDirectory(prefix=".cuda-stage-", dir=out.parent) as temp:
        pack = Path(temp) / "pack"
        notices = pack / "notices"
        notices.mkdir(parents=True)
        files = {}
        for source in audit["archives"]:
            filename = source["filename"]
            if not SAFE.fullmatch(filename) or not filename.endswith(".zip"):
                raise ValueError("invalid pinned archive name")
            path = inputs / filename
            check(path, source)
            license_dir = notices / path.stem
            license_dir.mkdir()
            with zipfile.ZipFile(path) as archive:
                selected = {pin["member"] for pin in source["files"]}
                matching = [entry.filename for entry in archive.infolist() if entry.filename in selected]
                if len(matching) != len(selected) or set(matching) != selected:
                    raise ValueError(f"{filename}: missing or duplicate pinned member")
                for pin in source["files"]:
                    name = pin["file"]
                    if not SAFE.fullmatch(name) or name in {".", ".."}:
                        raise ValueError("invalid pinned member name")
                    executable = name.lower().endswith(".dll")
                    if executable and name.casefold() in {key.casefold() for key in files}:
                        raise ValueError(f"{name}: duplicate DLL")
                    destination = (pack if executable else license_dir) / name
                    member = archive.getinfo(pin["member"])
                    if member.is_dir() or member.file_size != pin["bytes"]:
                        raise ValueError(f"{name}: ZIP member size mismatch")
                    # Write only the pinned flat name, not the archived path.
                    with archive.open(member) as src, destination.open("xb") as dst:
                        shutil.copyfileobj(src, dst, 2**20)
                    check(destination, pin)
                    if executable:
                        files[name] = {k: pin[k] for k in ("bytes", "sha256")}
        if not {"onnxruntime.dll", "onnxruntime_providers_cuda.dll", "onnxruntime_providers_shared.dll"} <= files.keys():
            raise ValueError("missing required ORT DLL")
        staged_worker = pack / WORKER
        shutil.copyfile(worker, staged_worker)
        check(staged_worker, worker_pin)
        files[WORKER] = worker_pin
        manifest_sha = save(pack / "cuda-manifest.json", {"ort_version": "1.24.3", "files": files})
        save(pack / "local-provenance.json", {
            "disposition": "local_qualification_only_not_for_distribution",
            "supply_audit_sha256": AUDIT_SHA256,
            "locally_attested_worker_source_commit": worker_commit,
            "manifest_sha256": manifest_sha,
        })
        if out.exists() or out.is_symlink():
            raise ValueError("output appeared while staging")
        pack.rename(out)
    return manifest_sha


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--audit", required=True, type=Path)
    parser.add_argument("--inputs", required=True, type=Path)
    parser.add_argument("--worker", required=True, type=Path)
    parser.add_argument("--worker-sha256", required=True)
    parser.add_argument("--worker-bytes", required=True, type=int)
    parser.add_argument("--worker-commit", required=True)
    parser.add_argument("--out", required=True, type=Path)
    args = parser.parse_args()
    if not re.fullmatch(r"[a-f0-9]{64}", args.worker_sha256) or not re.fullmatch(
            r"[a-f0-9]{40}", args.worker_commit) or args.worker_bytes <= 0:
        parser.error("worker SHA-256, byte length and source commit must be pinned")
    try:
        audit = args.audit.read_bytes()
        if sha256(audit).hexdigest() != AUDIT_SHA256:
            raise ValueError("unexpected supply audit SHA-256")
        result = stage(json.loads(audit), args.inputs, args.worker, {
            "sha256": args.worker_sha256, "bytes": args.worker_bytes,
        }, args.worker_commit, args.out)
    except (OSError, ValueError, zipfile.BadZipFile) as exc:
        parser.error(str(exc))
    print(result)


if __name__ == "__main__":
    main()
