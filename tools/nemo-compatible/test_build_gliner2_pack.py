from contextlib import redirect_stdout
import hashlib
import io
import json
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch
import zipfile

import build_gliner2_pack as builder


class PackTests(unittest.TestCase):
    def setUp(self):
        self.temp = tempfile.TemporaryDirectory()
        self.addCleanup(self.temp.cleanup)
        self.root = Path(self.temp.name)
        names = {
            "encoder.onnx": b"synthetic encoder",
            "head.onnx": b"synthetic head",
            "tokenizer.json": b"synthetic tokens",
            "README.md": b"synthetic source card",
        }
        self.graphs = self.root / "graphs"
        self.checkpoint = self.root / "source"
        self.graphs.mkdir()
        self.checkpoint.mkdir()
        pins = {}
        for file, data in names.items():
            (self.graphs if file.endswith(".onnx") else self.checkpoint).joinpath(file).write_bytes(data)
            pins[file] = {
                "name": file,
                "bytes": len(data),
                "max_bytes": len(data),
                "sha256": hashlib.sha256(data).hexdigest(),
            }
        self.root.joinpath("gliner2-native-pack.json").write_text(json.dumps({
            "source_revision": "example",
            "files": [value for file, value in pins.items() if file != "README.md"],
        }))
        card = self.checkpoint.joinpath("README.md").read_bytes()
        self.root.joinpath("assets.json").write_text(json.dumps({
            "gliner2": {
                "revision": "example",
                "files": {"README.md": [len(card), hashlib.sha256(card).hexdigest()]},
            }
        }))
        licenses = self.root / "licenses"
        licenses.mkdir()
        licenses.joinpath("Microsoft-DeBERTa-MIT.txt").write_text("test MIT license")
        licenses.joinpath("Apache-2.0.txt").write_text("test license")
        licenses.joinpath("GLiNER2-conversion-NOTICE.txt").write_text("test notice")

    def build(self, name):
        destination = self.root / name
        argv = ["build", "--graphs", str(self.graphs), "--checkpoint", str(self.checkpoint),
                "--output", str(destination)]
        with patch.object(builder, "HERE", self.root), patch("sys.argv", argv), redirect_stdout(io.StringIO()):
            builder.main()
        return destination

    def test_archive_reproducibility_and_notices(self):
        left = self.build("first.zip")
        right = self.build("second.zip")
        self.assertEqual(left.read_bytes(), right.read_bytes())
        with zipfile.ZipFile(left) as pack:
            self.assertEqual(
                set(pack.namelist()),
                {"encoder.onnx", "head.onnx", "tokenizer.json", "UPSTREAM-MODEL-CARD.md",
                 "LICENSE-Apache-2.0.txt", "LICENSE-DeBERTa-MIT.txt", "NOTICE.txt"},
            )
        with self.assertRaises(FileExistsError):
            self.build("first.zip")

    def test_unauthorized_bytes_never_reach_output(self):
        self.graphs.joinpath("head.onnx").write_bytes(b"synthetic Head")
        with self.assertRaisesRegex(ValueError, "differs from pinned input"):
            self.build("bad.zip")
        self.assertFalse(self.root.joinpath("bad.zip").exists())
        self.assertFalse(list(self.root.glob(".gliner2-pack-*")))


if __name__ == "__main__":
    unittest.main()
