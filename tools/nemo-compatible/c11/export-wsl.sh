#!/usr/bin/env bash
# Runs only the local C11 exporter. No training, no access to the corpus.
set -euo pipefail
here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
repo="$(cd "$here/../../.." && pwd)"
py="${PSEUDOCRAFT_G25_PYTHON:-$HOME/dataset2/ft-env-g25/bin/python}"
exporter="${PSEUDOCRAFT_C11_EXPORTER:-$here/export_boundary_v1.py}"
[[ -x "$py" ]] || { echo >&2 "Environnement GLiNER2.5 introuvable : $py"; exit 2; }
if [[ "${1:-}" == "--install-export-deps" ]]; then
  shift
  uv pip install --python "$py" --no-deps --require-hashes -r "$here/requirements-export.lock"
fi
"$py" -c 'import gliner2, onnx, onnxscript' >/dev/null || {
  echo >&2 "Dépendances d’export ONNX manquantes : relancez avec --install-export-deps."
  exit 2
}
ort="$("$py" - <<'PY'
import importlib.metadata
from pathlib import Path
import onnxruntime
if importlib.metadata.version("onnxruntime") != "1.24.3":
    raise SystemExit("ONNX Runtime 1.24.3 CPU est requis pour la parité.")
path = Path(onnxruntime.__file__).parent / "capi/libonnxruntime.so.1.24.3"
if not path.is_file():
    raise SystemExit("Bibliothèque WSL libonnxruntime.so.1.24.3 introuvable.")
print(path.resolve())
PY
)"
crate="$repo/tools/nemo-compatible/rust/Cargo.toml"
target="${PSEUDOCRAFT_C11_TARGET:-$HOME/dataset2/c11-export-target}"
cargo build --manifest-path "$crate" --locked --release --example c11_parity --features c11-boundary --target-dir "$target"
exec "$py" "$here/export_c11.py" --parity-runner "$target/release/examples/c11_parity" \
  --ort "$ort" --s2-labels "$repo/crates/anonym-core/src/nemo_s2_labels.json" --exporter "$exporter" "$@"
