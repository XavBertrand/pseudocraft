#!/usr/bin/env bash
set -euo pipefail

fail() { printf 'Erreur : %s\n' "$*" >&2; exit 1; }

backend=cpu
backend_seen=false
hybrid=false
python_args=(-PythonExe 'C:\Users\bertr\miniforge3\envs\py311_llm\python.exe' -AllowPythonLauncherFallback)
usage() { fail "Usage : ${0##*/} [--hybrid|--names] [--backend cpu|cuda] [--python-exe <chemin Windows>]"; }
python_seen=false
names=false
while (($#)); do
    if [[ $1 == --hybrid ]]; then
        ! "$hybrid" || usage
        hybrid=true
        shift
        continue
    fi
    if [[ $1 == --names ]]; then
        ! "$names" || usage
        names=true
        shift
        continue
    fi
    (( $# >= 2 )) && [[ -n $2 && $2 != --* ]] || usage
    case "$1" in
        --backend)
            ! "$backend_seen" && [[ "$2" == cpu || "$2" == cuda ]] || usage
            backend=$2
            backend_seen=true
            ;;
        --python-exe)
            ! "$python_seen" || usage
            python_args=(-PythonExe "$2")
            python_seen=true
            ;;
        *) usage ;;
    esac
    shift 2
done
profile_args=(-S2)
if "$hybrid"; then
    [[ $backend == cpu ]] || fail "Le profil hybride expérimental nécessite le backend CPU."
    profile_args=(-S2 -Hybrid)
fi
if "$names"; then
    ! "$hybrid" || fail "--names et --hybrid sont exclusifs."
    [[ $backend == cpu ]] || fail "Le dictionnaire des noms nécessite le backend CPU."
    profile_args=(-S2 -Names)
fi
[[ -n ${WSL_DISTRO_NAME:-} ]] || fail "Lancez ce script dans le terminal WSL."
for tool in git rsync wslpath mktemp sha256sum stat pwsh.exe; do
    command -v "$tool" >/dev/null || fail "Outil introuvable : $tool. Vérifiez le PATH WSL et, pour pwsh.exe, l’installation de PowerShell 7.4 ou supérieur côté Windows."
done

cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.."
root=$(pwd -P)
for file in crates/pdfium-worker/Cargo.toml crates/windows-sandbox/Cargo.toml \
    scripts/select-windows-build-tools.ps1 \
    tools/m3b/pack-windows-portable.ps1 tools/m3b/collect-distribution-notices.py \
    tools/m3b/build-windows-prerequisites.ps1 tools/m3b/inspect-windows-imports.ps1; do
    [[ -f $file ]] || fail "Fichier absent : $file. Cet arbre doit contenir le packaging Windows léger et le worker PDFium de la PR #18."
done

windows_temp=$(pwsh.exe -NoProfile -NonInteractive -Command '[IO.Path]::GetTempPath()') ||
    fail "PowerShell 7 ne démarre pas. Vérifiez l’interopérabilité WSL et Windows."
windows_temp=${windows_temp%$'\r'}
[[ $windows_temp =~ ^[[:alpha:]]:\\ ]] ||
    fail "Le dossier temporaire Windows doit se trouver sur un lecteur local, accessible en écriture depuis WSL."
temp=$(wslpath -u "$windows_temp") || fail "Impossible de convertir le chemin temporaire Windows."
snapshot=$(mktemp -d -- "${temp%/}/pseudocraft.XXXXXXXX") ||
    fail "Impossible de créer un dossier temporaire sur le lecteur Windows."
trap 'rm -rf -- "$snapshot"' EXIT

printf 'Copie de l’arbre de travail actuel sur le lecteur Windows…\n'
head=$(git rev-parse --verify HEAD) || fail "Impossible d’identifier la révision de départ."
git ls-files -z --cached --others --exclude-standard --deduplicate |
    while IFS= read -r -d '' file; do
        [[ -e $file || -L $file ]] || continue
        [[ -f $file && ! -L $file ]] || fail "Entrée incompatible avec l’instantané Windows : $file"
        printf '%s\0' "$file"
    done |
    rsync -r --from0 --files-from=- -- ./ "$snapshot/" ||
    fail "Échec de la copie. Vérifiez l’espace disque, les droits et les noms de fichiers Windows."
[[ $(git rev-parse --verify HEAD) == "$head" ]] ||
    fail "La révision Git a changé pendant la copie. Relancez la commande."

(
    cd -- "$snapshot"
    helper=$(wslpath -w "$PWD/scripts/build-portable-windows.ps1")
    pwsh.exe -NoProfile -NonInteractive -File "$helper" -Backend "$backend" "${profile_args[@]}" "${python_args[@]}"
) || fail "Le build Windows a échoué. Consultez le diagnostic ci-dessus."

zip_name=PseudoCraft-Windows-x64-Portable-DEV.zip
source_zip="$snapshot/target/$zip_name"
[[ -s $source_zip ]] || fail "Le ZIP de développement est absent ou vide."
output="$root/target/portable-windows"
mkdir -p -- "$output" || fail "Impossible de créer le dossier de sortie."
run=$(mktemp -d -- "$output/build-XXXXXXXX") || fail "Impossible de créer le dossier du build."
zip="$run/$zip_name"
cp -- "$source_zip" "$run/.zip-en-cours" &&
    mv -- "$run/.zip-en-cours" "$zip" || fail "Impossible de copier le ZIP dans $run."
size=$(stat -c %s -- "$zip") || fail "Impossible de lire la taille du ZIP."
hash=$(sha256sum < "$zip") || fail "Impossible de calculer le SHA-256 du ZIP."
profile=S2
"$hybrid" && profile='S2 + hybride CP4 (lexical-temporal-hybrid)'
"$names" && profile='S2 + dictionnaire des noms (names-dictionary)'
printf '\nVariante : %s\nProfil : %s\nZIP : %s\nTaille : %s octets\nSHA-256 : %s\n' "$backend" "$profile" "$zip" "$size" "${hash%% *}"
