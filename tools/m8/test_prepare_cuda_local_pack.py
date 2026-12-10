import importlib.util
import contextlib
import hashlib
import io
import json
from pathlib import Path
import struct
from types import SimpleNamespace
import tempfile
import unittest
from unittest.mock import patch
import zipfile


def load(file):
    spec = importlib.util.spec_from_file_location(file, Path(__file__).with_name(file))
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


prep = load("prepare-cuda-local-pack.py")
qual = load("qualify-cuda.py")


def pin(raw):
    return {"bytes": len(raw), "sha256": hashlib.sha256(raw).hexdigest()}


class Pack(unittest.TestCase):
    def setUp(self):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.root = Path(folder.name)
        self.worker = self.root / "worker.exe"
        pe = bytearray(90)
        pe[:2] = b"MZ"
        struct.pack_into("<I", pe, 60, 64)
        pe[64:70] = b"PE\0\0\x64\x86"
        pe[88:90] = b"\x0b\x02"
        self.worker.write_bytes(pe)
        self.wpin = pin(pe)
        self.archive = self.root / "ort.zip"
        records = []
        with zipfile.ZipFile(self.archive, "w") as archive:
            for name in ("onnxruntime.dll", "onnxruntime_providers_cuda.dll",
                         "onnxruntime_providers_shared.dll", "LICENSE"):
                raw = name.encode()
                member = "vendor/bin/" + name
                archive.writestr(member, raw)
                records.append(dict(file=name, member=member, **pin(raw)))
        self.audit = {"archives": [dict(filename="ort.zip", files=records, **pin(self.archive.read_bytes()))]}
        self.audit_file = self.root / "audit.json"
        self.audit_file.write_text(json.dumps(self.audit), encoding="utf-8")
        self.out = self.root / "pack"

    def run_cli(self, out=None):
        args = ["prepare", "--audit", str(self.audit_file), "--inputs", str(self.root),
                "--worker", str(self.worker), "--worker-sha256", self.wpin["sha256"],
                "--worker-bytes", str(self.wpin["bytes"]), "--worker-commit", "a" * 40,
                "--out", str(out or self.out)]
        output = io.StringIO()
        with patch.object(prep, "AUDIT_SHA256", pin(self.audit_file.read_bytes())["sha256"]), \
                patch("sys.argv", args), contextlib.redirect_stdout(output):
            prep.main()
        return output.getvalue().strip()

    def test_cli_pack_is_deterministic_and_accepted_by_actual_qualifier(self):
        ours = self.run_cli()
        self.assertEqual(self.run_cli(self.root / "same"), ours)
        result = qual.verify_gpu_pack(SimpleNamespace(
            cuda_manifest=self.out / "cuda-manifest.json", cuda_manifest_sha256=ours,
            cuda_ort=self.out / "onnxruntime.dll", qwen_worker=self.out / prep.WORKER,
        ))
        self.assertEqual(result, ours)
        self.assertEqual((self.out / "notices" / "ort" / "LICENSE").read_bytes(), b"LICENSE")

    def test_archive_bad_digest_does_not_publish(self):
        with self.archive.open("ab") as archive:
            archive.write(b"altered")
        with contextlib.redirect_stderr(io.StringIO()), self.assertRaises(SystemExit):
            self.run_cli()
        self.assertFalse(self.out.exists())

    def test_good_archive_but_bad_member_digest_does_not_publish(self):
        self.audit["archives"][0]["files"][0]["sha256"] = "0" * 64
        self.audit_file.write_text(json.dumps(self.audit))
        with contextlib.redirect_stderr(io.StringIO()), self.assertRaises(SystemExit):
            self.run_cli()
        self.assertFalse(self.out.exists())

    def test_worker_wrong_pin_fails(self):
        self.wpin["sha256"] = "0" * 64
        with contextlib.redirect_stderr(io.StringIO()), self.assertRaises(SystemExit):
            self.run_cli()
        self.assertFalse(self.out.exists())

    def test_worker_wrong_machine_fails_even_with_matching_hash(self):
        pe = bytearray(self.worker.read_bytes())
        pe[69] = 0x14
        self.worker.write_bytes(pe)
        self.wpin = pin(pe)
        with contextlib.redirect_stderr(io.StringIO()), self.assertRaises(SystemExit):
            self.run_cli()
        self.assertFalse(self.out.exists())

    def test_existing_destination_is_untouched(self):
        self.out.mkdir()
        (self.out / "old").write_bytes(b"existing")
        with contextlib.redirect_stderr(io.StringIO()), self.assertRaises(SystemExit):
            self.run_cli()
        self.assertEqual((self.out / "old").read_bytes(), b"existing")


if __name__ == "__main__":
    unittest.main()
