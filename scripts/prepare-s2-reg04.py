"""Generate only the frozen, public synthetic witness, not VAL or QUAL."""
import hashlib
import json
from pathlib import Path
import sys

corpus_root = Path(__file__).resolve().parents[1] / "benchmarks/legal-fr-synth"
sys.path.insert(0, str(corpus_root))
import corpus  # noqa: E402

rows = json.loads((corpus_root / "sources/reg.json").read_text(encoding="utf-8"))
row, = (row for row in rows if row["id"] == "REG-04")
source, oracle = corpus.parse(row, "reg")
truth = corpus.encode(oracle)
expected = {
    "REG-04.txt": (source, "28a08d17f4d1e17fd4dc34fb9dd41c4c6fcf23228c1c1f222104885631bcfe98"),
    "REG-04.json": (truth, "522b645b165dcc772aa0572f725757dd039ab9b88ce17944aec58d1a4d9c744c"),
}
target = Path(sys.argv[1]) / "regression"
target.mkdir(parents=True)
for name, (body, pin) in expected.items():
    if hashlib.sha256(body).hexdigest() != pin:
        raise ValueError(f"Frozen synthetic witness differs: {name}")
    (target / name).write_bytes(body)
