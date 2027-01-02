#!/usr/bin/env bash
# Signs the description of a release, which PseudoCraft checks before updating.
# The private key stays encrypted, outside the repository, and is never printed.
#
# openssl asks for its password on the terminal. Only for tests, the variable
# SIGN_RELEASE_TEST_PASS_FD names a file descriptor holding a throwaway one.
set +x
set -euo pipefail
export LC_ALL=C
umask 077

fail() { printf 'Erreur : %s\n' "$*" >&2; exit 1; }
usage() { fail "Usage : ${0##*/} creer-cle <fichier privé> | signer <zip> <clé privée> | verifier <zip>"; }

root=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd -P)
public_key_file="$root/apps/desktop/src-tauri/update-public-key.txt"
for tool in openssl od sha256sum stat mktemp cmp; do
    command -v "$tool" >/dev/null || fail "Outil introuvable : $tool."
done

pass_in=()
pass_out=()
if [[ -n ${SIGN_RELEASE_TEST_PASS_FD:-} ]]; then
    [[ $SIGN_RELEASE_TEST_PASS_FD =~ ^[0-9]+$ ]] || fail "SIGN_RELEASE_TEST_PASS_FD doit être un descripteur."
    pass_in=(-passin "fd:$SIGN_RELEASE_TEST_PASS_FD")
    pass_out=(-passout "fd:$SIGN_RELEASE_TEST_PASS_FD")
fi

# Refuses this folder, and any other working tree of the same repository.
outside_repository() {
    local folder=$1 common other
    while :; do
        [[ ! $folder -ef $root ]] || return 1
        [[ $folder != / ]] || break
        folder=$(dirname -- "$folder")
    done
    common=$(git -C "$root" rev-parse --path-format=absolute --git-common-dir 2>/dev/null) || return 0
    other=$(git -C "$1" rev-parse --path-format=absolute --git-common-dir 2>/dev/null) || return 0
    [[ ! $other -ef $common ]]
}

create_key() {
    local file=$1 folder private public
    folder=$(cd -- "$(dirname -- "$file")" 2>/dev/null && pwd -P) || fail "Dossier introuvable pour la clé privée."
    file="$folder/$(basename -- "$file")"
    outside_repository "$folder" || fail "La clé privée doit rester hors du dépôt."
    [[ ! -e $file && ! -L $file ]] || fail "Ce fichier existe déjà ; il n’est pas écrasé."
    # Held in memory only, and passed on through pipes: a here-string could
    # leave the unencrypted key in a temporary file.
    private=$(openssl genpkey -algorithm ed25519) || fail "Impossible de créer la clé."
    public=$(printf '%s\n' "$private" | openssl pkey -pubout -outform DER | od -An -v -tx1 | tr -d ' \n')
    public=${public: -64}
    (set -C; : > "$file") 2>/dev/null || fail "Impossible de créer le fichier de la clé."
    trap 'rm -f -- "$file"' EXIT
    printf '%s\n' "$private" | openssl pkey -aes-256-cbc -out "$file" "${pass_out[@]}" ||
        fail "Impossible de protéger la clé par un mot de passe."
    trap - EXIT
    printf 'Clé privée créée et protégée par mot de passe. Sauvegardez-la hors du dépôt.\n'
    printf 'Clé publique, à copier dans apps/desktop/src-tauri/update-public-key.txt :\n%s\n' "$public"
}

# The exact bytes which are signed, for a ZIP named as a release. Sets `version`.
describe() {
    local zip=$1 name size hash number='(0|[1-9][0-9]*)'
    [[ -f $zip ]] || fail "ZIP introuvable."
    name=$(basename -- "$zip")
    [[ $name =~ ^PseudoCraft-($number\.$number\.$number)-Windows-x64\.zip$ ]] ||
        fail "Nom attendu : PseudoCraft-X.Y.Z-Windows-x64.zip."
    version=${BASH_REMATCH[1]}
    size=$(stat -c %s -- "$zip")
    (( size > 0 )) || fail "Le ZIP est vide."
    hash=$(sha256sum < "$zip")
    printf '{"schema":1,"product":"PseudoCraft","version":"%s","file":"%s","size":%s,"sha256":"%s"}' \
        "$version" "$name" "$size" "${hash%% *}"
}

# Verifies a signature with the public key of this repository.
check_signature() {
    local json=$1 signature=$2 key='' der
    [[ -f $public_key_file ]] && key=$(< "$public_key_file")
    key=${key%$'\r'}
    [[ $key =~ ^[0-9a-f]{64}$ ]] || fail "Le dépôt ne contient pas de clé publique valide."
    [[ -f $json && -f $signature ]] || fail "Description ou signature absente."
    [[ $(stat -c %s -- "$signature") == 64 ]] || fail "Signature invalide."
    # An Ed25519 public key in DER: a fixed header, then its 32 bytes.
    der="302a300506032b6570032100$key"
    printf '%b' "$(printf '%s' "$der" | sed 's/../\\x&/g')" > "$work/public.der"
    openssl pkeyutl -verify -pubin -keyform DER -inkey "$work/public.der" -rawin \
        -in "$json" -sigfile "$signature" >/dev/null 2>&1 ||
        fail "La signature ne correspond pas à la clé publique du dépôt."
}

sign() {
    local zip=$1 private=$2 folder stem
    [[ -f $private ]] || fail "Clé privée introuvable."
    folder=$(dirname -- "$zip")
    work=$(mktemp -d -- "$folder/.signature-XXXXXXXX") || fail "Impossible d’écrire à côté du ZIP."
    trap 'rm -rf -- "$work"' EXIT
    describe "$zip" > "$work/update.json"
    stem="$folder/PseudoCraft-$version-update.json"
    openssl pkeyutl -sign -rawin -inkey "$private" "${pass_in[@]}" \
        -in "$work/update.json" -out "$work/update.json.sig" ||
        fail "Signature impossible : vérifiez la clé et son mot de passe."
    check_signature "$work/update.json" "$work/update.json.sig"
    chmod 644 -- "$work/update.json" "$work/update.json.sig"
    mv -f -- "$work/update.json" "$stem"
    mv -f -- "$work/update.json.sig" "$stem.sig"
    printf 'Description : %s\nSignature : %s.sig\n' "$stem" "$stem"
}

verify() {
    local zip=$1 stem
    work=$(mktemp -d) || fail "Impossible de créer un dossier temporaire."
    trap 'rm -rf -- "$work"' EXIT
    describe "$zip" > "$work/expected.json"
    stem="$(dirname -- "$zip")/PseudoCraft-$version-update.json"
    check_signature "$stem" "$stem.sig"
    cmp -s -- "$work/expected.json" "$stem" || fail "La description signée ne correspond pas à ce ZIP."
    printf 'Signature et ZIP vérifiés : version %s.\n' "$version"
}

# update-trial.sh reuses the functions above; run, this script does one of:
[[ ${BASH_SOURCE[0]} == "$0" ]] || return 0
case "${1:-}" in
    creer-cle) (( $# == 2 )) && [[ -n $2 ]] || usage; create_key "$2" ;;
    signer) (( $# == 3 )) && [[ -n $2 && -n $3 ]] || usage; sign "$2" "$3" ;;
    verifier) (( $# == 2 )) && [[ -n $2 ]] || usage; verify "$2" ;;
    *) usage ;;
esac
