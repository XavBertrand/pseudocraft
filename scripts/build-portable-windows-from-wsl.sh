#!/usr/bin/env bash
set -euo pipefail

fail() { printf 'Erreur : %s\n' "$*" >&2; exit 1; }

backend=cpu
backend_seen=false
python_args=(-PythonExe 'C:\Users\bertr\miniforge3\envs\py311_llm\python.exe' -AllowPythonLauncherFallback)
usage() { fail "Usage : ${0##*/} [--names] [--audio] [--release] [--backend cpu|cuda] [--python-exe <chemin Windows>]
       [--update-trial <origine> <clé publique d’essai> --trial-version X.Y.Z]"; }
python_seen=false
names=false
audio=false
release=false
trial_origin=
trial_key=
trial_version=
while (($#)); do
    if [[ $1 == --names ]]; then
        ! "$names" || usage
        names=true
        shift
        continue
    fi
    if [[ $1 == --release ]]; then
        ! "$release" || usage
        release=true
        shift
        continue
    fi
    if [[ $1 == --audio ]]; then
        ! "$audio" || usage
        audio=true
        shift
        continue
    fi
    if [[ $1 == --update-trial ]]; then
        (( $# >= 3 )) && [[ -z $trial_origin && -n $2 && -n $3 ]] || usage
        trial_origin=$2
        trial_key=$3
        shift 3
        continue
    fi
    (( $# >= 2 )) && [[ -n $2 && $2 != --* ]] || usage
    case "$1" in
        --backend)
            ! "$backend_seen" && [[ "$2" == cpu || "$2" == cuda ]] || usage
            backend=$2
            backend_seen=true
            ;;
        --trial-version)
            [[ -z $trial_version ]] || usage
            trial_version=$2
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
if "$names"; then
    [[ $backend == cpu ]] || fail "Le dictionnaire des noms nécessite le backend CPU."
    profile_args=(-S2 -Names)
fi
# The version with names transcribes recordings, as the Windows script says.
"$names" && audio=true
if "$audio"; then
    "$names" || fail "La transcription nécessite --names."
    profile_args+=(-Audio)
fi
! "$release" || "$names" || fail "--release nécessite --names."
# A trial of the update: never published, it asks a server on this machine.
trial=false
if [[ -n $trial_origin$trial_version ]]; then
    [[ -n $trial_origin && -n $trial_version ]] || fail "--update-trial et --trial-version vont ensemble."
    ! "$release" || fail "--release refuse --update-trial."
    "$names" || fail "--update-trial nécessite --names."
    [[ $trial_origin =~ ^http://127\.0\.0\.1:[1-9][0-9]{0,4}$ ]] && (( ${trial_origin##*:} <= 65535 )) ||
        fail "Origine d’essai attendue : http://127.0.0.1:<port>."
    [[ $trial_key =~ ^[0123456789abcdef]{64}$ ]] || fail "Clé publique d’essai invalide."
    number='(0|[1-9][0-9]*)'
    [[ $trial_version =~ ^$number\.$number\.$number$ ]] || fail "Version d’essai attendue : X.Y.Z."
    profile_args+=(-TrialOrigin "$trial_origin" -TrialKey "$trial_key" -TrialVersion "$trial_version")
    trial=true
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
zip_name=PseudoCraft-Windows-x64-Portable-DEV.zip
if "$release"; then
    [[ -z $(git status --porcelain) ]] || fail "--release exige un arbre Git propre."
    # Without its public key, a published version could never be updated.
    key=$(cat apps/desktop/src-tauri/update-public-key.txt 2>/dev/null) || key=
    [[ ${key%$'\r'} =~ ^[0123456789abcdef]{64}$ ]] ||
        fail "--release exige la clé publique de mise à jour dans apps/desktop/src-tauri/update-public-key.txt (scripts/sign-release.sh creer-cle)."
    version=$(sed -n 's/^ *"version": *"\([0-9][0-9.]*\)",$/\1/p' apps/desktop/src-tauri/tauri.conf.json)
    [[ -n $version ]] || fail "Version introuvable dans tauri.conf.json."
    zip_name=PseudoCraft-$version-Windows-x64.zip
    # The executables record the folders they were built from: a shared folder
    # keeps the name of the Windows account out of them.
    temp=$(wslpath -u 'C:\Users\Public') || fail "Impossible de trouver le dossier public de Windows."
fi
snapshot=$(mktemp -d -- "${temp%/}/pseudocraft.XXXXXXXX") ||
    fail "Impossible de créer un dossier temporaire sur le lecteur Windows."
trap 'rm -rf -- "$snapshot"' EXIT
"$trial" && zip_name=PseudoCraft-$trial_version-Windows-x64.zip

# Replaces the version on the lines chosen by an awk condition, and checks that
# as many lines changed as expected.
set_version() {
    local file="$snapshot/$1" count=$2 condition=$3
    awk -v new="$trial_version" -v count="$count" "$condition"' && done < count {
        if (sub(/[0-9]+\.[0-9]+\.[0-9]+/, new)) done++
    } { print } END { exit done != count }' "$file" > "$file.trial" && mv -- "$file.trial" "$file" ||
        fail "Version introuvable dans $1."
}

printf 'Copie de l’arbre de travail actuel sur le lecteur Windows…\n'
head=$(git rev-parse --verify HEAD) || fail "Impossible d’identifier la révision de départ."
if "$release"; then
    printf 'Version publiée : commit %s\n' "$head"
    profile_args+=(-ReleaseCommit "$head")
    # Downloaded crates go under the same neutral folder.
    export CARGO_HOME
    CARGO_HOME="$(wslpath -w "$snapshot")\\cargo-home"
    export WSLENV="${WSLENV:+$WSLENV:}CARGO_HOME/w"
fi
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
# Only in the copy: every file which the build reads.
if "$trial"; then
    desktop=apps/desktop
    set_version "$desktop/src-tauri/tauri.conf.json" 1 '/^  "version": "/'
    set_version "$desktop/package.json" 1 '/^  "version": "/'
    set_version "$desktop/package-lock.json" 2 '/^ *"version": "/'
    set_version "$desktop/src-tauri/Cargo.toml" 1 '/^version = "/'
    # In Cargo.lock, the line after the application's name.
    set_version Cargo.lock 1 'previous == "name = \"anonymapp\"" { found = 1 } { previous = $0 } found'
fi

(
    cd -- "$snapshot"
    helper=$(wslpath -w "$PWD/scripts/build-portable-windows.ps1")
    pwsh.exe -NoProfile -NonInteractive -File "$helper" -Backend "$backend" "${profile_args[@]}" "${python_args[@]}"
) || fail "Le build Windows a échoué. Consultez le diagnostic ci-dessus."

source_zip="$snapshot/target/$zip_name"
[[ -s $source_zip ]] || fail "Le ZIP est absent ou vide."
output="$root/target/portable-windows"
mkdir -p -- "$output" || fail "Impossible de créer le dossier de sortie."
folder_prefix=build
"$trial" && folder_prefix=ESSAI-MISE-A-JOUR-$trial_version
run=$(mktemp -d -- "$output/$folder_prefix-XXXXXXXX") || fail "Impossible de créer le dossier du build."
zip="$run/$zip_name"
cp -- "$source_zip" "$run/.zip-en-cours" &&
    mv -- "$run/.zip-en-cours" "$zip" || fail "Impossible de copier le ZIP dans $run."
size=$(stat -c %s -- "$zip") || fail "Impossible de lire la taille du ZIP."
hash=$(sha256sum < "$zip") || fail "Impossible de calculer le SHA-256 du ZIP."
if "$release"; then
    printf '%s  %s\n' "${hash%% *}" "$zip_name" > "$zip.sha256" || fail "Impossible d’écrire l’empreinte."
    printf '\nCommit : %s\nEmpreinte : %s.sha256\n' "$head" "$zip"
fi
profile=S2
"$names" && profile='S2 + dictionnaire des noms (names-dictionary)'
"$audio" && profile+=' + transcription (audio)'
printf '\nVariante : %s\nProfil : %s\nZIP : %s\nTaille : %s octets\nSHA-256 : %s\n' "$backend" "$profile" "$zip" "$size" "${hash%% *}"
if "$trial"; then
    printf '\nESSAI DE MISE À JOUR — ne pas publier.\nVersion %s, qui demande les mises à jour à %s.\n' "$trial_version" "$trial_origin"
fi
