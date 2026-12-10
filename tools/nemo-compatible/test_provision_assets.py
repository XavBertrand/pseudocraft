import hashlib
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch
import io

from provision_assets import materialize


class Response(io.BytesIO):
    def geturl(self):
        return "https://upstream.example.test/file"


class AssetTest(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.path = Path(temp.name) / "asset"
        self.data = b"frozen-synthetic-bytes"
        self.digest = hashlib.sha256(self.data).hexdigest()

    def call(self, fetch=False):
        materialize(self.path, "https://upstream.example.test/file", len(self.data), self.digest, fetch)

    def test_verify_only_never_touches_network(self):
        with patch("provision_assets.urlopen") as network:
            with self.assertRaises(ValueError):
                self.call()
            self.path.write_bytes(self.data)
            self.call()
            self.call(fetch=True)
            network.assert_not_called()

    def test_publish_only_verified_bytes(self):
        with patch("provision_assets.urlopen", return_value=Response(self.data)):
            self.call(fetch=True)
        self.assertEqual(self.data, self.path.read_bytes())

    def test_bad_download_preserves_destination_and_cleans_up(self):
        self.path.write_bytes(b"old")
        for payload in (self.data[:-1], self.data + b"!", b"x" * len(self.data)):
            with self.subTest(payload=payload):
                with patch("provision_assets.urlopen", return_value=Response(payload)):
                    with self.assertRaises(ValueError):
                        self.call(fetch=True)
                self.assertEqual(self.path.read_bytes(), b"old")
                self.assertEqual(list(self.path.parent.iterdir()), [self.path])


if __name__ == "__main__":
    unittest.main()
