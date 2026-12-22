#!/usr/bin/env bash
# Compile and test the desktop crate with the Windows toolchain, from WSL, on a
# snapshot of the current working tree. Produces no ZIP and publishes nothing.
set -euo pipefail

fail() { printf 'Erreur : %s\n' "$*" >&2; exit 1; }
usage() { fail "Usage : ${0##*/} [--package <crate>] [--features <liste>] [--ignored] [filtre de test]"; }

features=lexical-temporal-hybrid
features_seen=false
filter=
package=anonymapp
ignored=false
while (($#)); do
    case "$1" in
        --features)
            (( $# >= 2 )) && ! "$features_seen" && [[ $2 =~ ^[a-z0-9][a-z0-9,-]*$ ]] || usage
            features=$2
            features_seen=true
            shift 2
            ;;
        --package)
            (( $# >= 2 )) && [[ $2 =~ ^[a-z][a-z0-9-]*$ ]] || usage
            package=$2
            shift 2
            ;;
        --ignored)
            ignored=true
            shift
            ;;
        -*) usage ;;
        *)
            [[ -z $filter && -n $1 ]] || usage
            filter=$1
            shift
            ;;
    esac
done

[[ -n ${WSL_DISTRO_NAME:-} ]] || fail "Lancez ce script dans le terminal WSL."
for tool in git rsync wslpath mktemp pwsh.exe; do
    command -v "$tool" >/dev/null || fail "Outil introuvable : $tool. Vérifiez le PATH WSL et, pour pwsh.exe, l’installation de PowerShell 7.4 ou supérieur côté Windows."
done

cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.."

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
printf 'Révision : %s (arbre de travail, modifications locales incluses)\n' "$head"

status=0
(
    cd -- "$snapshot"
    helper=$(wslpath -w "$PWD/scripts/test-desktop-windows.ps1")
    arguments=(-Package "$package" -Features "$features")
    ! "$ignored" || arguments+=(-Ignored)
    [[ -z $filter ]] || arguments+=(-Filter "$filter")
    pwsh.exe -NoProfile -NonInteractive -File "$helper" "${arguments[@]}"
) || status=$?
exit "$status"
