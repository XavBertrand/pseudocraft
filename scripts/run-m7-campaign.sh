#!/usr/bin/env bash
# Compare Presidio and PseudoCraft on pinned public synthetic bytes. On PRs,
# also measure the base PseudoCraft engine on the same runner before the candidate.
set -euo pipefail
export PYTHONDONTWRITEBYTECODE=1
cd "$(dirname "$0")/.."
: "${RUNNER_TEMP:?Use an explicit scratch directory outside the checkout}"
profile="${M7_CAMPAIGN_PROFILE:-baseline}"
dataset="${M7_CAMPAIGN_DATASET:-combined}"
case "$dataset" in
    combined) datasets=(gretel-fr-finance fr-pii-bench openpii-fr) ;;
    gretel-fr-finance|fr-pii-bench|openpii-fr) datasets=("$dataset") ;;
    *) echo 'Unknown public campaign dataset.' >&2; exit 2 ;;
esac
case "$profile" in baseline|full) ;; *) echo 'Unsupported public campaign profile.' >&2; exit 2;; esac
RUNNER_TEMP="$(cd "$RUNNER_TEMP" && pwd)"
cache="$RUNNER_TEMP/m7-campaign-cache"
work=$(mktemp -d "$RUNNER_TEMP/m7-campaign.XXXXXXXX")
reference="${M7_CAMPAIGN_REFERENCE:-}"
reference_tree=
cleanup() {
    if [[ -n "$reference_tree" ]]; then
        git worktree remove --force "$reference_tree" || return
    fi
    rm -rf -- "$work"
}
trap cleanup EXIT
if [[ -n "$reference" ]]; then
    [[ "$reference" =~ ^[0-9a-f]{40}$ ]] || { echo 'Invalid reference commit.' >&2; exit 2; }
    git worktree add --quiet --detach "$work/reference" "$reference"
    reference_tree="$work/reference"
    # The qualification schema is identical on each side of the comparison,
    # even when the base predates a new evidence field. Only test harness
    # files are copied; the reference production engine stays untouched.
    evaluator=crates/anonym-core/examples/m7_qualification
    cp "$evaluator/main.rs" "$evaluator/risk.rs" "$reference_tree/$evaluator/"
fi
out="$RUNNER_TEMP/m7-campaign-reports"
mkdir -p "$cache" "$out"

python -m pip install --disable-pip-version-check 'pyarrow==26.0.1' -r benchmarks/m7/presidio-requirements.txt
python -m pip download --only-binary=:all: --no-deps --dest "$work" 'onnxruntime==1.24.3'
python - "$work" <<'PY'
import hashlib, json, pathlib, sys, zipfile
directory = pathlib.Path(sys.argv[1])
cfg = json.loads(pathlib.Path("tools/m2/runtime-assets.json").read_text())["wsl"]
wheel, = directory.glob("onnxruntime-*.whl")
with zipfile.ZipFile(wheel) as archive:
    member = archive.getinfo("onnxruntime/capi/" + cfg["file"])
    if member.file_size != cfg["bytes"]:
        raise SystemExit("Incorrect runtime size")
    data = archive.read(member)
if hashlib.sha256(data).hexdigest() != cfg["sha256"]:
    raise SystemExit("Incorrect runtime fingerprint")
(directory / "libonnxruntime.so").write_bytes(data)
PY

if ! test -f "$cache/gliner-model/model.onnx"; then
    python tools/m3b/prepare-offline-models.py "$work/models" gliner
    asset=$(python -c 'import json; print(json.load(open("tools/m3b/model-release.json"))["file"])')
    mkdir -p "$cache/gliner-model"
    unzip -q "$work/models/gliner/$asset" -d "$cache/gliner-model"
    rm -f -- "$work/models/gliner/$asset"
fi
(cd "$cache/gliner-model"; sha256sum --strict -c "$OLDPWD/tools/m2/local-model.sha256")

python "${reference_tree:-.}/benchmarks/m7/external_corpora.py" --fetch --datasets "${datasets[@]}" \
    --profile "$profile" --cache "$cache/public" --output "$work/public.json" --stats "$out/corpus-stats.json"
reference_status=0
if [[ -n "$reference_tree" ]]; then
    # Retain both reports even if a measurement exits nonzero. Its original
    # status is propagated below; the policy check independently checks evidence.
    (
        cd "$reference_tree"
        CARGO_TARGET_DIR="$work/reference-target" cargo run --release --locked \
            -p anonym-core --features native --example m7_qualification -- run full \
            "$work/public.json" "$cache/gliner-model" "$work/libonnxruntime.so" \
            "$out/reference-pseudocraft.json" "$out/reference-pseudocraft.md"
    ) || reference_status=$?
fi
engine_status=0
cargo run --release --locked -p anonym-core --features native --example m7_qualification -- run full \
    "$work/public.json" "$cache/gliner-model" "$work/libonnxruntime.so" "$out/pseudocraft.json" "$out/pseudocraft.md" \
    || engine_status=$?
# Preserve review/error diagnostics when the evaluator produced a report
# but signalled a failure. Never convert that failure into a successful CI.
if [[ -s "$out/pseudocraft.json" ]]; then
    python benchmarks/m7/residual_impact.py --report "$out/pseudocraft.json" --metadata "$out/corpus-stats.json" \
        --json "$out/residual-impact.json" --markdown "$out/residual-impact.md"
fi
if (( engine_status != 0 )); then
    exit "$engine_status"
fi
if (( reference_status != 0 )); then
    exit "$reference_status"
fi
python benchmarks/m7/presidio_fr.py "$work/public.json" "$work/spans.json"
python benchmarks/m7/compare_engines.py --corpus "$work/public.json" --pseudocraft "$out/pseudocraft.json" \
    --presidio "$work/spans.json" --json "$out/comparison.json" --markdown "$out/comparison.md"
