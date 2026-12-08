#!/usr/bin/env bash
# Run a Windows-native, local-private PDF qualification. No uploads.
set +x
set -euo pipefail

usage() {
    printf 'Usage: %s --build-dir DIR --manifest FILE --ocr-assets DIR --gliner-dir DIR --ort-dll FILE --report NEW.json [--profile NAME]\n' "${0##*/}"
}
fail() { printf '%s\n' "$*" >&2; exit 1; }

declare -A params=()
while (( $# )); do
    case $1 in
        -h|--help) usage; exit 0 ;;
        --build-dir|--manifest|--ocr-assets|--gliner-dir|--ort-dll|--report|--profile)
            [[ $# -ge 2 && -n $2 && $2 != --* && ! -v params[$1] ]] || fail 'Option manquante ou répétée.'
            params[$1]=$2; shift 2 ;;
        *) usage >&2; exit 2 ;;
    esac
done
for required in --build-dir --manifest --ocr-assets --gliner-dir --ort-dll --report; do
    [[ -v params[$required] ]] || { usage >&2; exit 2; }
done
profile=${params[--profile]:-nominal}
[[ $profile =~ ^[A-Za-z0-9._-]{1,48}$ ]] || fail 'Profil invalide : utilisez un libellé générique sans donnée privée.'
for marker in CI GITHUB_ACTIONS RUNNER_TEMP CONTINUOUS_INTEGRATION GITLAB_CI TF_BUILD BUILD_BUILDID JENKINS_URL TEAMCITY_VERSION APPVEYOR CIRCLECI BUILDKITE DRONE TRAVIS; do
    [[ ! -v $marker ]] || fail 'Qualification privée interdite en CI.'
done
[[ -n ${WSL_DISTRO_NAME:-} ]] || fail 'Exécutez depuis WSL.'
for tool in wslpath sha256sum realpath python3 git pwsh.exe; do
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
hash_models() {
python3 - "$ocr" "$gliner" <<'PYTHON'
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
}
model_sha=$(hash_models)
ort=$(wsl_local "${params[--ort-dll]}") || fail 'DLL ONNX Runtime introuvable.'
[[ -f $ort && ! -L $ort && ${ort##*/} == onnxruntime.dll ]] || fail 'DLL ONNX Runtime invalide.'
ort_win=$(winpath "$ort") || fail 'DLL ONNX Runtime hors volume Windows.'
hash_ort() {
python3 - "$root/tools/m2/runtime-assets.json" "$ort" <<'PYTHON'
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
}
ort_sha=$(hash_ort)
assets_win=$(winpath "$build/assets") || fail 'Assets Windows introuvables.'

files=(m7_pdf_end_to_end.exe assets/pseudocraft-pdfium-worker.exe assets/pdfium.dll)
for f in "${files[@]}" SHA256SUMS REVISIONS; do
    [[ -s $build/$f && -f $build/$f && ! -L $build/$f ]] || fail 'Build M7 incomplet ou redirigé.'
done
[[ ! -L $build/assets ]] || fail 'Assets du build redirigés.'
build_sums() { (cd -- "$build" && sha256sum -- "${files[@]}"); }
binary_sums=$(build_sums)
[[ $(head -c 1024 -- "$build/SHA256SUMS") == "$binary_sums" ]] ||
    fail 'Empreintes du build incohérentes.'
mapfile -t revisions < "$build/REVISIONS"
[[ ${#revisions[@]} == 4 && ${revisions[0]} =~ ^[0-9a-f]{40}$ && ${revisions[1]} =~ ^[0-9a-f]{40}$
    && ${revisions[2]} =~ ^[0-9a-f]{40}$ && ${revisions[3]} =~ ^[0-9a-f]{64}$ ]] ||
    fail 'Provenance du build invalide.'
case "${revisions[0]}:${revisions[2]}" in
    28e0d09f5611104b5783a67bf12701eefac2dcb9:20c118d82437e6dc94d560d91396b5f1fc74c12c|\
    0cab16cfbcd3b96280a62de74658efaf439ac521:13d94f0aa43df4106bdf959cd71c21662c8540da) ;;
    *) fail 'SHA ou arbre de sources différent des deux révisions épinglées.' ;;
esac
[[ $(git -C "$root" rev-parse --verify HEAD) == "${revisions[1]}" ]] ||
    fail 'Utilisez le même commit d’outillage pour la compilation et le rejeu.'
harness_digest=$(git -C "$root" show "${revisions[1]}:crates/anonym-service/examples/m7_pdf_end_to_end.rs" | sha256sum)
[[ ${harness_digest%% *} == "${revisions[3]}" ]] || fail 'Source du banc différente de celle utilisée au build.'
mapfile -t digests <<< "$binary_sums"
manifest_before=$(head -c 1024 -- "$build/REVISIONS")
environment_sha=$(pwsh.exe -NoProfile -NonInteractive -Command '
    $ErrorActionPreference = "Stop"
    $os = Get-ItemProperty "HKLM:\SOFTWARE\Microsoft\Windows NT\CurrentVersion"
    $hostId = (Get-ItemProperty "HKLM:\SOFTWARE\Microsoft\Cryptography").MachineGuid
    if (!$hostId -or !$os.CurrentBuildNumber) { throw "Windows fingerprint unavailable" }
    $fields = @($hostId, $os.CurrentBuildNumber, $os.UBR, $env:PROCESSOR_ARCHITECTURE, $env:PROCESSOR_IDENTIFIER, [Environment]::ProcessorCount)
    [Convert]::ToHexString([Security.Cryptography.SHA256]::HashData([Text.Encoding]::UTF8.GetBytes(($fields -join "|")))).ToLowerInvariant()
' 2>/dev/null) || fail 'Impossible de vérifier l’environnement Windows.'
environment_sha=${environment_sha%$'\r'}
[[ $environment_sha =~ ^[0-9a-f]{64}$ ]] || fail 'Empreinte de l’environnement Windows invalide.'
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
[[ $(head -c 1024 -- "$build/REVISIONS") == "$manifest_before" && $(build_sums) == "$binary_sums" ]] ||
    fail 'Le banc ou les binaires ont changé pendant le rejeu.'
[[ $(hash_models) == "$model_sha" && $(hash_ort) == "$ort_sha" ]] ||
    fail 'Les actifs ont changé pendant le rejeu.'
printf '%s' "$data" | python3 -c '
import json, sys
doc=json.load(sys.stdin)
if (doc.get("schema"),doc.get("synthetic_only"),doc.get("worker_pinned"),doc.get("observable")) != (2,False,True,"durable_txt_export_native_dpapi"):
    raise SystemExit("Rapport incompatible avec le banc privé.")
source, tooling, tree, harness, manifest, ort, models, probe, worker, pdfium, runner, profile, status, filename = sys.argv[1:]
doc.update(source_commit=source, harness_commit=tooling, source_tree=tree, harness_source_sha256=harness, manifest_sha256=manifest, ort_sha256=ort, model_assets_sha256=models, probe_exe_sha256=probe, worker_exe_sha256=worker, pdfium_dll_sha256=pdfium, run_environment_sha256=runner, run_profile=profile, process_exit_code=int(status), review_mode="automatic_no_decisions")
with open(filename,"x",encoding="utf-8",newline="\n") as out:
    json.dump(doc,out,ensure_ascii=False,indent=2)
    out.write("\n")
' "${revisions[@]}" "$manifest_sha" "$ort_sha" "$model_sha" "${digests[0]%% *}" "${digests[1]%% *}" "${digests[2]%% *}" "$environment_sha" "$profile" "$status" "$report"
printf 'Rapport local enregistré (code du moteur de qualification : %s).\n' "$status"
exit "$status"
