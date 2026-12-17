"""Stage pinned v1 Windows qualification probes for the fictional dense ACC-02."""
from __future__ import annotations

import argparse
import hashlib
import json
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
REPORT = "legal-acceptance-v2-acc02-webview.json"
TEXT_PIN = "d3cd0b890f1f63820c4bda307a2c0ed84368c7a0dc8c54949387d2ecaf621463"
GOLD_PIN = "ddaa2495e5e83e1fd272ce8d96765027d5b386d5f39df9b09fc44101582f9abd"
OLD_TEXT = "470d733f65ab9a344a8b495d87176353ed071d5d41d948ef7c7dd88a92504257"
OLD_GOLD = "fabb2b5fd736521b21cc29935c2321733a765f39a3dc4dd23a0ac969f7cd83c5"

# V1 instrumentation must not silently change the separately qualified V2
# journey. These three files are the exact 5c77d13 versions; SOURCES below
# still verifies every byte before any fixture or script is staged.
FROZEN_V1 = {
    "scripts/windows-model-cache-e2e/run-ci.ps1",
    "scripts/windows-model-cache-e2e/run.py",
    "scripts/windows-legal-acceptance/run.py",
}


def source_path(root: Path, path: str) -> Path:
    if path in FROZEN_V1:
        return root / "benchmarks/legal-fr-acceptance-v2/frozen-v1" / path
    return root / path

# Hashes refer to repository bytes. Only CRLF conversion of scripts checked
# out on Windows is normalized before verifying these exact sources.
SOURCES = {
    "scripts/windows-model-cache-e2e/run-ci.ps1": "f5bab5e8d8a883ef2f75d2c9e50df6f4f9f6612a19bb02792bb68fe666f11f9a",
    "scripts/windows-model-cache-e2e/run.py": "74349a17ab4cf855d0b989c3a4b83f6882d87d50294058ff073137a2cc85a195",
    "scripts/windows-webview-e2e/native-dialog.ps1": "4cfe709992e2e8cbe61d79f904c4709497877db389614bf516ec46d32cea5302",
    "scripts/windows-legal-acceptance/run.py": "a420fef036bede8778cecb29c92213c292508f94248bd7e3c44d1c73738169af",
    "scripts/windows-model-cache-e2e/native_token.py": "52ebe1fd7b535846711fe89c5992d0f9857bbf8004229971e5fdda84edb9475f",
    "scripts/windows-model-cache-e2e/run-limited.ps1": "cc42a29827e95fb85f292d6b985009e6260096cd08da2514a15fcc19b45da42d",
    "scripts/windows-model-cache-e2e/standard-launch.cs": "535831d41b2fcd6192f1f89fb8fcab5cc33d67ec75011f14bd7023097c2d7121",
    "scripts/windows-webview-e2e/run.py": "0a0951e2c4adc00b0f7eed933846f9bf34bde69a3f6418aa3319304cfe84c742",
    "scripts/windows-nemo-e2e/run.py": "0f41aea8e73f6ed4be1ac521296bea2925cadf5c56e5b72807506445ea36e7f2",
    "scripts/windows-nemo-e2e/short-source.txt": "5b013bd01ae6e8a70adc952cd96e073a91c241750ad77041820b14f23b016eec",
    "tools/m2/local-model.sha256": "dd93c918fb63aa725566b181ddd04d7f68b5dc9ef5bab56c64cfe127a5e5df54",
    "tools/m3b/ocr-model-release.json": "b2ffa8ebd147eee39135bbc0af60305caa2422b9141df543fcdacd3b5784440f",
    "tools/m8/contextual-model.json": "1f6b6013c289983e76b6f091aff8a775254a762fde33c1c82a915d972c791a4e",
    "tools/nemo-compatible/gliner2-native-pack.json": "5ab188516a80a0a2ca85cd818273182a12064f74cf10e083b1c34673e5be8271",
    "tools/nemo-compatible/qwen3-4b-2507.json": "c12728258308924642a5540f3d8539b78ad2ae208bab25ae4032f9e17c0dd35d",
}
NAME = ("synthetic-acceptance", "synthetic-acceptance-v2-acc02")
CASE = ("ACC-01", "ACC-02")
REPLACEMENTS = {
    "scripts/windows-model-cache-e2e/run-ci.ps1": [
        (*CASE, 6), (OLD_TEXT, TEXT_PIN, 1), (OLD_GOLD, GOLD_PIN, 1),
        ("legal-acceptance-webview.json", REPORT, 2),
        ("pseudocraft-s2-verified-graphs", "pseudocraft-s2-v2-acc02-verified-graphs", 1),
    ],
    "scripts/windows-model-cache-e2e/run.py": [(*CASE, 3)],
    "scripts/windows-model-cache-e2e/run-limited.ps1": [
        # CreateProcessWithLogonW gives the signed-in test account a fresh
        # environment. Save's existing path guard must see a trustworthy
        # root. The outer harness already chose this disposable probe root;
        # use it rather than the wider administrative runner temp.
        ("        $env:PSEUDOCRAFT_CACHE_REQUIRE_MEDIUM = '1'",
         "        $env:PSEUDOCRAFT_CACHE_REQUIRE_MEDIUM = '1'\n"
         '        $env:RUNNER_TEMP = Split-Path -Parent $directory', 1),
    ],
    "scripts/windows-legal-acceptance/run.py": [
        (*CASE, 3), (*NAME, 2), (OLD_TEXT, TEXT_PIN, 1),
        ("legal-acceptance-webview.json", REPORT, 1),
        ('"s2_offline_native_webview2"', '"s2_offline_native_webview2_dense_v2"', 1),
        ('"Acceptation juridique fictive"', '"Acceptation juridique fictive V2"', 1),
        ("='Acceptation juridique fictive']", "='Acceptation juridique fictive V2']", 1),
    ],
    "scripts/windows-webview-e2e/native-dialog.ps1": [(*NAME, 5), (OLD_TEXT, TEXT_PIN, 1)],
}


def sha(data: bytes) -> str:
    return hashlib.sha256(data).hexdigest()


def read_regular(path: Path) -> bytes:
    if path.is_symlink() or not path.is_file():
        raise ValueError(f"not a regular input: {path.name}")
    return path.read_bytes()


def stage(root: Path, corpus: Path, destination: Path) -> None:
    fixtures = {name: read_regular(corpus / name) for name in ("ACC-02.txt", "ACC-02.json")}
    if sha(fixtures["ACC-02.txt"]) != TEXT_PIN or sha(fixtures["ACC-02.json"]) != GOLD_PIN:
        raise ValueError("the ACC-02 TXT and oracle do not match frozen v2")
    source = fixtures["ACC-02.txt"]
    decoded = source.decode("utf-8")
    oracle = json.loads(fixtures["ACC-02.json"])
    if "\r" in decoded or "\f" in decoded or decoded.startswith("\ufeff"):
        raise ValueError("the pinned TXT is not eligible for native byte-exact restoration")
    if oracle.get("id") != "ACC-02" or oracle.get("text_sha256") != TEXT_PIN or oracle.get("complete_sensitivity") is not True:
        raise ValueError("the pinned oracle has incorrect provenance")
    tree = {}
    for path, digest in SOURCES.items():
        data = read_regular(source_path(root, path)).replace(b"\r\n", b"\n")
        if sha(data) != digest:
            raise ValueError(f"the v1 probe changed: {path}")
        for old, new, expected in REPLACEMENTS.get(path, []):
            left, right = old.encode(), new.encode()
            if data.count(left) != expected:
                raise ValueError(f"unexpected replacement multiplicity in {path}")
            data = data.replace(left, right)
        tree[path] = data
    # Until every pin and substitution has passed, create nothing.
    destination.mkdir()
    (destination / "target").mkdir()
    for path, data in {**tree, **{"fixture/" + name: body for name, body in fixtures.items()}}.items():
        target = destination / path
        target.parent.mkdir(parents=True, exist_ok=True)
        target.write_bytes(data)


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--corpus", type=Path, required=True)
    parser.add_argument("--out", type=Path, required=True)
    args = parser.parse_args()
    stage(ROOT, args.corpus, args.out)
    print("Staged pinned v1 probes with the frozen dense ACC-02 fixture.")


if __name__ == "__main__":
    main()
