#!/usr/bin/env bash
# Run only the already-built, Windows-native diagnostic. No raw PDF is copied.
set +x
set -euo pipefail

fail() { printf 'Erreur : %s\n' "$*" >&2; exit 1; }
usage() {
    printf 'Usage : %s --build-dir <dossier du build Windows> --pdf <PDF local> [--markdown <nouveau fichier .md local>]\n' "${0##*/}"
}

build_dir= pdf= markdown=
while (( $# )); do
    case $1 in
        -h|--help) usage; exit 0 ;;
        --build-dir|--pdf|--markdown)
            [[ $# -ge 2 && -n $2 && $2 != --* ]] || fail 'Valeur de chemin manquante.'
            case $1 in
                --build-dir) [[ -z $build_dir ]] || fail 'Option --build-dir dupliquée.'; build_dir=$2 ;;
                --pdf) [[ -z $pdf ]] || fail 'Option --pdf dupliquée.'; pdf=$2 ;;
                --markdown) [[ -z $markdown ]] || fail 'Option --markdown dupliquée.'; markdown=$2 ;;
            esac
            shift 2 ;;
        *) usage >&2; fail 'Option inconnue.' ;;
    esac
done
[[ -n $build_dir && -n $pdf ]] || { usage >&2; fail '--build-dir et --pdf sont requis.'; }
[[ -n ${WSL_DISTRO_NAME:-} ]] || fail 'Exécutez ce script depuis WSL.'
for tool in wslpath sha256sum head; do
    command -v "$tool" >/dev/null || fail "Outil absent : $tool. Vérifiez le PATH et l’interopérabilité WSL."
done

winpath() {
    local value=$1 result
    [[ $value != '\\'* && $value != '//'* ]] || return 1
    if [[ $value =~ ^[[:alpha:]]:\\ ]]; then
        result=$value
    else
        result=$(wslpath -aw "$value" 2>/dev/null) || return 1
        result=${result%$'\r'}
    fi
    [[ $result =~ ^[[:alpha:]]:\\ ]] || return 1
    printf '%s' "$result"
}
if [[ -n $markdown ]]; then
    # WSL need not forward environment markers to the Windows process.
    for marker in CI CONTINUOUS_INTEGRATION GITHUB_ACTIONS GITLAB_CI TF_BUILD BUILD_BUILDID \
        JENKINS_URL TEAMCITY_VERSION APPVEYOR CIRCLECI BUILDKITE DRONE TRAVIS; do
        [[ ! -v $marker ]] || fail 'Markdown privé désactivé en environnement CI.'
    done
    [[ $markdown == *.[mM][dD] ]] || fail 'Le rapport doit porter l’extension .md.'
fi

build_win=$(winpath "$build_dir") || fail 'Le dossier du build doit être sur un volume Windows local.'
build_wsl=$(wslpath -u "$build_win" 2>/dev/null) || fail 'Dossier du build Windows inaccessible.'
[[ -d $build_wsl && ! -L $build_wsl ]] || fail 'Dossier du build absent ou redirigé.'
exe="${build_wsl%/}/pdfium_geometry_diagnostic.exe"
assets="${build_wsl%/}/assets"
[[ -s $exe && -f $exe && ! -L $exe && -d $assets && ! -L $assets ]] ||
    fail 'Binaire ou assets manquants. Exécutez le script de compilation Windows.'
checksum_files=(pdfium_geometry_diagnostic.exe assets/pseudocraft-pdfium-worker.exe assets/pdfium.dll)
manifest=$build_wsl/SHA256SUMS
[[ -f $manifest && ! -L $manifest ]] || fail 'Manifeste du build absent ou redirigé.'
for file in "${checksum_files[@]}"; do
    [[ -s "$build_wsl/$file" && -f "$build_wsl/$file" && ! -L "$build_wsl/$file" ]] ||
        fail 'Binaire ou asset absent ou redirigé.'
done
# Do not interpret manifest contents as filenames. The known artifact list
# is hashed directly; the manifest is only a local corruption check.
expected=$(head -c 1024 -- "$manifest" 2>/dev/null) || fail 'Manifeste du build illisible.'
actual=$(cd -- "$build_wsl" && sha256sum -- "${checksum_files[@]}" 2>/dev/null) ||
    fail 'Impossible de vérifier les fichiers compilés.'
[[ $expected == "$actual" ]] || fail 'Les empreintes du build ne concordent pas. Recompilez.'
assets_win=$(winpath "$assets") || fail 'Les assets doivent être sur un volume Windows local.'
pdf_win=$(winpath "$pdf") || fail 'Le PDF doit être sur un volume Windows local (pas un partage WSL ou UNC).'
args=(--pdf "$pdf_win" --assets "$assets_win")
if [[ -n $markdown ]]; then
    report_win=$(winpath "$markdown") || fail 'Le rapport doit être sur un volume Windows local.'
    args+=(--markdown "$report_win")
fi
# The compiled-in pins, local paths and create-new output are checked by the
# Windows broker/CLI. Do not copy the PDF or materialise any auxiliary text.
exec "$exe" "${args[@]}"
