#!/usr/bin/env bash
# Build the standalone research adapter against this checkout's stock crates.
set -euo pipefail
here=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)
repo=$(cd -- "$here/../.." && pwd)
if (($# != 1)); then
  echo "usage: $0 OUTPUT" >&2
  exit 2
fi
artifact=$(realpath -m -- "$1")
log=$(mktemp)
trap 'rm -f -- "$log"' EXIT
(
  cd -- "$repo"
  cargo build --locked --release -p anonym-service --features pdf-compat-research \
    --message-format=json >"$log"
)
python3 - "$log" "$here/reader.rs" "$artifact" <<'PY'
import json
from pathlib import Path
import subprocess
import sys

log, source, output = sys.argv[1:]
names = {"anonym_service", "anonym_core", "serde_json"}
libs = {}
for row in map(json.loads, Path(log).read_text().splitlines()):
    name = row.get("target", {}).get("name")
    if row["reason"] == "compiler-artifact" and name in names:
        for path in row["filenames"]:
            if path.endswith(".rlib"):
                libs[name] = path
if set(libs) != names:
    raise SystemExit("missing Cargo libraries: " + ", ".join(sorted(names - set(libs))))
deps = Path(libs["serde_json"]).parent
paths = ["-L", f"dependency={deps}"]
for path in sorted(deps.parent.glob("build/*/out")):
    paths.extend(("-L", f"native={path}"))
arguments = ["rustc", "--edition=2024", "-O", *paths]
for name, path in sorted(libs.items()):
    arguments.extend(("--extern", f"{name}={path}"))
subprocess.run([*arguments, source, "-o", output], check=True)
PY
