#!/usr/bin/env python3
"""Exercise the local CLI with invented text only; no external model or upload."""
import json
from pathlib import Path
import subprocess
import sys
import tempfile


def main():
    binary = Path(sys.argv[1]).resolve(strict=True)
    with tempfile.TemporaryDirectory(prefix="m73-synthetic-") as tmp:
        root = Path(tmp)
        # Unique synthetic canaries; the original UTF-8 bytes are not normalized.
        text = "Équipe : Maëlle Brumel signe. Référence métier XX-2048.\n"
        marked = "Maëlle Brumel"
        start = text.encode().index(marked.encode())
        end = start + len(marked.encode())
        source = root / "synthetic-private-name.txt"
        source.write_bytes(b"\xef\xbb\xbf" + text.encode())
        oracle = root / "oracle.json"
        oracle.write_text(json.dumps([{"span": {"start": start, "end": end}, "category": "person"}]))
        gold = root / "gold.json"
        gold.write_text(json.dumps({"mentions": [
            {"start": start, "end": end, "category": "person", "owner": 982676313}
        ]}))
        command = [str(binary), "--txt", str(source), "--oracle", str(oracle),
                   "--gold", str(gold), "--out", str(root)]
        p = subprocess.run(command, capture_output=True, timeout=30, check=False)
        assert p.returncode == 0, "oracle CLI did not succeed"
        aggregate = root / "identity-aggregate.json"
        contents = aggregate.read_bytes()
        assert not (root / "identity-private.json").exists(), "private trace must be opt-in"
        summary = json.loads(contents)
        assert summary["counts"]["identity_mentions"] == 1
        assert summary["reference_scores"]["exact_typed_matches"] == 1
        assert summary["strict_rewrite"] == "rewritten_and_reversed"
        for marker in (marked.encode(), b"XX-2048", b"982676313", source.name.encode()):
            assert marker not in contents and marker not in p.stdout and marker not in p.stderr
        assert subprocess.run(command, capture_output=True, timeout=30, check=False).returncode != 0
        assert aggregate.read_bytes() == contents, "reports must never be overwritten"
        detailed_dir = root / "explicit-private"
        detailed_dir.mkdir(mode=0o700)
        detailed = command[:-1] + [str(detailed_dir), "--private-report"]
        assert subprocess.run(detailed, capture_output=True, timeout=30, check=False).returncode == 0
        private = json.loads((detailed_dir / "identity-private.json").read_bytes())
        assert private["source"] == text
        assert private["replacements"][0]["source"] == {"start": start, "end": end}
        assert private["replacements"][0]["pseudonym"] != marked
    print("M7.3 synthetic CLI/opt-in/confidentiality smoke: PASS")


if __name__ == "__main__":
    main()
