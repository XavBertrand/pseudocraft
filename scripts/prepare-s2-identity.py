"""Materialize only hash-checked public DEV and REG synthetic fixtures."""
import json
from pathlib import Path
import sys

corpus_root = Path(__file__).resolve().parents[1] / "benchmarks/legal-fr-synth"
sys.path.insert(0, str(corpus_root))
import corpus  # noqa: E402


def prepare(target):
    manifest = json.loads((corpus_root / "manifest.json").read_bytes())
    # The complete manifest is metadata; do not read VAL or QUAL inputs.
    pins = {row["id"]: row for row in manifest["documents"]}
    material = []
    for split, expected in (("dev", 22), ("reg", 4)):
        rows = json.loads((corpus_root / "sources" / f"{split}.json").read_bytes())
        if len(rows) != expected or len({row["id"] for row in rows}) != expected:
            raise ValueError(f"Unexpected synthetic {split} fixture count")
        for row in rows:
            text, oracle = corpus.parse(row, split)
            truth = corpus.encode(oracle)
            pin = pins[row["id"]]
            if (corpus.sha(text), corpus.sha(truth)) != (
                pin["sha256"],
                pin["ground_truth_sha256"],
            ):
                raise ValueError(f"Frozen synthetic witness differs: {row['id']}")
            material.append((row["id"], text, truth))
    target.mkdir(parents=True, exist_ok=False)
    for name, text, truth in material:
        (target / f"{name}.txt").write_bytes(text)
        (target / f"{name}.json").write_bytes(truth)


if __name__ == "__main__":
    prepare(Path(sys.argv[1]))
