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
        evidence = summary["identity_evidence"]
        assert evidence["schema_version"] == 1 and not evidence["truncated"]
        assert evidence["locally_rejected_then_offered"] == 0
        assert "events" not in evidence and "private_reproposals" not in evidence
        assert "identity_evidence" in private["trace"]
        assert private["locally_rejected_review_candidates"] == []
        assert private["source"] == text
        assert private["replacements"][0]["source"] == {"start": start, "end": end}
        assert private["replacements"][0]["pseudonym"] != marked
        shadow_dir = root / "shadow"
        shadow_dir.mkdir(mode=0o700)
        shadow_run = command[:-1] + [str(shadow_dir), "--shadow", "--private-report"]
        assert subprocess.run(shadow_run, capture_output=True, timeout=30, check=False).returncode == 0
        shadow = json.loads((shadow_dir / "identity-private.json").read_bytes())
        aggregate_shadow = (shadow_dir / "identity-aggregate.json").read_bytes()
        assert shadow["summary"]["shadow"]["status"] == "observed"
        assert shadow["shadow_decisions"][0]["disposition"] == "singleton"
        assert shadow["summary"]["counts"] == summary["counts"]
        assert shadow["summary"]["strict_rewrite"] == summary["strict_rewrite"]
        assert [x["detection"] for x in shadow["retained"]] == [x["detection"] for x in private["retained"]]
        assert [x["identity_group"] for x in shadow["retained"]] == [x["identity_group"] for x in private["retained"]]
        assert shadow["pending"] == private["pending"]
        for marker in (marked.encode(), b"XX-2048", b"982676313", source.name.encode(), b'"anchor"', b'"shadow_decisions"'):
            assert marker not in aggregate_shadow
        analysis_dir = root / "analysis"
        analysis_dir.mkdir(mode=0o700)
        query = root / "query.txt"
        query.write_text(marked, encoding="utf-8")
        analyzer = [sys.executable, str(Path(__file__).with_name("analyze.py")),
                    "--report", str(detailed_dir / "identity-private.json")]
        found = subprocess.run(analyzer + ["--out", str(analysis_dir), "--query-file", str(query)],
                               capture_output=True, timeout=30, check=False)
        assert found.returncode == 0, "offline analysis of a real diagnostic report failed"
        for name in ("analyse-aggregate.json", "analyse-aggregate.md"):
            for marker in (marked.encode(), b"XX-2048", b"982676313", source.name.encode()):
                assert marker not in (analysis_dir / name).read_bytes()
        assert json.loads((analysis_dir / "FOCUS.json").read_bytes()) == [{"start": start, "end": end}]
        compiled = root / "compiled"
        compiled.mkdir(mode=0o700)
        prepare = analyzer + ["--out", str(compiled), "--txt", str(source), "--annotations", str(gold)]
        result = subprocess.run(prepare, capture_output=True, timeout=30, check=False)
        assert result.returncode == 0, "compiling exact references from local annotations failed"
        assert json.loads((compiled / "ORACLE.json").read_bytes()) == json.loads(oracle.read_bytes())
        replay_dir = root / "replayed"
        replay_dir.mkdir(mode=0o700)
        replay = subprocess.run([str(binary), "--txt", str(source), "--out", str(replay_dir),
                                 "--gold", str(compiled / "GOLD.json"), "--oracle",
                                 str(compiled / "ORACLE.json")], capture_output=True,
                                timeout=30, check=False)
        assert replay.returncode == 0, "compiled oracle could not be replayed"
        measures = json.loads((replay_dir / "identity-aggregate.json").read_bytes())
        assert measures["reference_scores"]["exact_typed_matches"] == 1
        assert measures["strict_rewrite"] == "rewritten_and_reversed"
    print("M7.3 synthetic CLI/opt-in/confidentiality smoke: PASS")


if __name__ == "__main__":
    main()
