#!/usr/bin/env bash
# One-time, local, no-network-after-provisioning reference capture.
set -euo pipefail

mode=capture
if [[ ${1:-} == --replay && $# == 3 ]]; then
    mode=replay
    root=$(realpath "$2")
    output=$(realpath "$3")
    [[ -f "$output" ]]
elif [[ $# == 4 ]]; then
    root=$(realpath "$1")
    model=$(realpath "$2")
    ort=$(realpath "$3")
    output=$(realpath -m "$4")
    [[ -d "$model" && -f "$ort" && ! -e "$output" && -d "$(dirname "$output")" ]]
else
    echo "Usage: $0 PINNED_REPOSITORY MODEL_DIR ORT_LIBRARY NEW_CAPTURE.json" >&2
    echo "       $0 --replay PINNED_REPOSITORY EXISTING_CAPTURE.json" >&2
    exit 2
fi
reference=02b698c3ee0b527964795bfaa88ba7e6f7cff5a7
adapter=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
[[ $(git -C "$root" rev-parse "$reference^{commit}") == "$reference" ]]
work=$(mktemp -d)
trap 'rm -rf -- "$work"' EXIT
git -C "$root" archive "$reference" | tar -xf - -C "$work"
python3 -B "$work/benchmarks/legal-fr-acceptance-v2/corpus.py" build --out "$work/corpus"
cp "$adapter/capture_s2.rs" "$work/crates/anonym-core/src/txt/capture_s2.rs"

# Enable the untouched production policy for this test-only feature mix. No
# model initialization, policy code, rule or threshold is changed. The source
# checkout and any built application are not edited.
python3 - "$work/crates/anonym-core/src/txt.rs" <<'PY'
from pathlib import Path
import sys
p = Path(sys.argv[1])
s = p.read_text()
before = '#[cfg(feature = "nemo-live-s2")]\npub(crate) mod experimental_s2;'
after = '''#[cfg(any(feature = "nemo-live-s2", all(test, feature = "nemo-replay")))]
pub(crate) mod experimental_s2;
#[cfg(all(test, feature = "native", feature = "nemo-replay"))]
mod capture_s2;'''
assert s.count(before) == 1, "unexpected pinned S2 module gate"
p.write_text(s.replace(before, after))
PY

export PSEUDOCRAFT_CORE_V2_CAPTURE_CORPUS="$work/corpus"
cd "$work"
if [[ $mode == replay ]]; then
    export PSEUDOCRAFT_CORE_V2_CAPTURE_OUTPUT="$output"
    match='txt::capture_s2::replay_public_s2_acceptance'
    # The fixture contains f32 scores carried as JSON numbers as well as native
    # f64 scores. Use exact decimal round trips when reading, not a tolerance.
    cargo test --release --locked --offline -p anonym-core --features native,nemo-replay,serde_json/float_roundtrip --lib "$match" -- --exact --ignored --nocapture
else
    export PSEUDOCRAFT_CORE_V2_CAPTURE_MODEL="$model"
    export PSEUDOCRAFT_CORE_V2_CAPTURE_ORT="$ort"
    export PSEUDOCRAFT_CORE_V2_CAPTURE_OUTPUT="$work/capture.json"
    match='txt::capture_s2::capture_public_s2_acceptance'
    cargo test --release --locked --offline -p anonym-core --features native,nemo-replay --lib "$match" -- --exact --ignored --nocapture
    test -s "$PSEUDOCRAFT_CORE_V2_CAPTURE_OUTPUT"
    install -m 0644 "$PSEUDOCRAFT_CORE_V2_CAPTURE_OUTPUT" "$output"
    sha256sum "$output"
fi
