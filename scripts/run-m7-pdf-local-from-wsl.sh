#!/usr/bin/env bash
# Run a Windows-native, local-private PDF qualification. No uploads.
set +x
set -euo pipefail

usage() {
    printf 'Usage: %s --build-dir DIR --manifest FILE --ocr-assets DIR --gliner-dir DIR --ort-dll FILE --report NEW.json\n' "${0##*/}"
}
fail() { printf '%s\n' "$*" >&2; exit 1; }

declare -A params=()
while (( $# )); do
    case $1 in
        -h|--help) usage; exit 0 ;;
        --build-dir|--manifest|--ocr-assets|--gliner-dir|--ort-dll|--report)
            [[ $# -ge 2 && -n $2 && $2 != --* && ! -v params[$1] ]] || fail 'Option manquante ou répétée.'
            params[$1]=$2; shift 2 ;;
        *) usage >&2; exit 2 ;;
    esac
done
[[ ${#params[@]} == 6 ]] || { usage >&2; exit 2; }
for marker in CI GITHUB_ACTIONS RUNNER_TEMP CONTINUOUS_INTEGRATION GITLAB_CI TF_BUILD BUILD_BUILDID JENKINS_URL TEAMCITY_VERSION APPVEYOR CIRCLECI BUILDKITE DRONE TRAVIS; do
    [[ ! -v $marker ]] || fail 'Qualification privée interdite en CI.'
done
[[ -n ${WSL_DISTRO_NAME:-} ]] || fail 'Exécutez depuis WSL.'
for tool in wslpath sha256sum realpath python3; do
    command -v "$tool" >/dev/null || fail "Outil absent : $tool."
done

winpath() {
    local value=$1 result
    [[ $value != '\\'* && $value != '//'* ]] || return 1
    result=$(wslpath -aw "$value" 2>/dev/null) || return 1
    result=${result%$'\r'}
    [[ $result =~ ^[[:alpha:]]:\\ ]] || return 1
    printf '%s' "$result"
}
wsl_local() {
    local win path
    win=$(winpath "$1") || return 1
    path=$(wslpath -u "$win" 2>/dev/null) || return 1
    printf '%s' "${path%$'\r'}"
}
root=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd -P)
outside_repo() { [[ $1 != "$root" && $1 != "$root/"* ]]; }

build=$(wsl_local "${params[--build-dir]}") || fail 'Build sur volume Windows local requis.'
manifest=$(wsl_local "${params[--manifest]}") || fail 'Manifeste sur volume Windows local requis.'
report=$(wsl_local "${params[--report]}") || fail 'Rapport sur volume Windows local requis.'
[[ -d $build && ! -L $build && -f $manifest && ! -L $manifest && $report == *.json ]] ||
    fail 'Build, manifeste ou extension du rapport invalide.'
manifest=$(realpath -e -- "$manifest")
report_parent=$(realpath -e -- "$(dirname -- "$report")") || fail 'Dossier de rapport inexistant.'
report="$report_parent/$(basename -- "$report")"
outside_repo "$manifest" && outside_repo "$report" || fail 'Gardez manifeste et rapport hors du dépôt.'
[[ ! -e $report && ! -L $report ]] || fail 'Le rapport doit être un fichier nouveau.'
# Re-check canonicalized paths: links must not redirect to non-Windows storage.
manifest_win=$(winpath "$manifest") || fail 'Manifeste redirigé hors du volume Windows.'
winpath "$report" >/dev/null || fail 'Rapport redirigé hors du volume Windows.'
ocr_win=$(winpath "${params[--ocr-assets]}") || fail 'Modèles OCR introuvables.'
gliner_win=$(winpath "${params[--gliner-dir]}") || fail 'Modèle GLiNER introuvable.'
ocr=$(wsl_local "${params[--ocr-assets]}") || fail 'Modèles OCR introuvables.'
gliner=$(wsl_local "${params[--gliner-dir]}") || fail 'Modèle GLiNER introuvable.'
model_sha=$(python3 - "$ocr" "$gliner" <<'PYTHON'
import hashlib, pathlib, sys
digest = hashlib.sha256()
for argument in sys.argv[1:]:
    root = pathlib.Path(argument)
    if not root.is_dir() or root.is_symlink():
        raise SystemExit("Dossier de modèles manquant ou redirigé.")
    for local in sorted(root.rglob("*")):
        if local.is_symlink():
            raise SystemExit("Fichier de modèle redirigé.")
        if local.is_file():
            with local.open("rb") as f:
                digest.update(local.relative_to(root).as_posix().encode() + b"\0")
                digest.update(hashlib.file_digest(f, "sha256").digest())
    digest.update(b"\0")
print(digest.hexdigest())
PYTHON
)
ort=$(wsl_local "${params[--ort-dll]}") || fail 'DLL ONNX Runtime introuvable.'
[[ -f $ort && ! -L $ort && ${ort##*/} == onnxruntime.dll ]] || fail 'DLL ONNX Runtime invalide.'
ort_win=$(winpath "$ort") || fail 'DLL ONNX Runtime hors volume Windows.'
ort_sha=$(python3 - "$root/tools/m2/runtime-assets.json" "$ort" <<'PYTHON'
import hashlib, json, pathlib, sys
pin, runtime = map(pathlib.Path, sys.argv[1:])
files = json.loads(pin.read_text(encoding="utf-8"))["windows"]["files"]
for key, expected in files.items():
    leaf = pathlib.Path(key).name
    if not leaf.endswith(".dll"):
        continue
    local = runtime.with_name(leaf)
    if not local.is_file() or local.is_symlink():
        raise SystemExit("DLL ONNX Runtime manquante ou redirigée.")
    with local.open("rb") as f:
        if hashlib.file_digest(f, "sha256").hexdigest() != expected:
            raise SystemExit("Empreinte ONNX Runtime incorrecte.")
print(files["onnxruntime/capi/onnxruntime.dll"])
PYTHON
)
assets_win=$(winpath "$build/assets") || fail 'Assets Windows introuvables.'

files=(m7_pdf_end_to_end.exe assets/pseudocraft-pdfium-worker.exe assets/pdfium.dll)
for f in "${files[@]}" SHA256SUMS REVISIONS; do
    [[ -s $build/$f && -f $build/$f && ! -L $build/$f ]] || fail 'Build M7 incomplet ou redirigé.'
done
[[ ! -L $build/assets ]] || fail 'Assets du build redirigés.'
[[ $(head -c 1024 -- "$build/SHA256SUMS") == "$(cd -- "$build" && sha256sum -- "${files[@]}")" ]] ||
    fail 'Empreintes du build incohérentes.'
mapfile -t revisions < "$build/REVISIONS"
[[ ${#revisions[@]} == 2 && ${revisions[0]} =~ ^[0-9a-f]{40}$ && ${revisions[1]} =~ ^[0-9a-f]{40}$ ]] ||
    fail 'Provenance du build invalide.'
manifest_sha=$(sha256sum -- "$manifest"); manifest_sha=${manifest_sha%% *}

# Capture private output locally; never emit document material or forward tool
# stderr. Only the aggregate JSON engine schema may reach the local report.
set +e
data=$("$build/m7_pdf_end_to_end.exe" --local-private "$manifest_win" "$assets_win" "$ocr_win" "$gliner_win" "$ort_win" 2>/dev/null)
status=$?
set -e
if [[ -z $data ]]; then
    fail "Qualification interrompue (code $status), sans rapport. Vérifiez le manifeste, les PDF et les modèles locaux."
fi
manifest_after=$(sha256sum -- "$manifest")
[[ $manifest_sha == "${manifest_after%% *}" ]] || fail 'Le manifeste a changé pendant le rejeu.'
printf '%s' "$data" | python3 -c '
import json, sys
doc=json.load(sys.stdin)
assert (doc["schema"],doc["synthetic_only"],doc["worker_pinned"],doc["observable"]) == (1,False,True,"durable_txt_export_native_dpapi")
source, tooling, manifest, ort, models, status, filename = sys.argv[1:]
doc.update(source_commit=source, harness_commit=tooling, manifest_sha256=manifest, ort_sha256=ort, model_assets_sha256=models, process_exit_code=int(status), review_mode="automatic_no_decisions")
with open(filename,"x",encoding="utf-8",newline="\n") as out:
    json.dump(doc,out,ensure_ascii=False,indent=2)
    out.write("\n")
' "${revisions[0]}" "${revisions[1]}" "$manifest_sha" "$ort_sha" "$model_sha" "$status" "$report"
printf 'Rapport local enregistré (code du moteur de qualification : %s).\n' "$status"
exit "$status"
