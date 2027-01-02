#!/usr/bin/env bash
# Tests scripts/sign-release.sh, and the refusal of a release build without a
# public key. Every key is a throwaway one, created in a temporary folder.
set -euo pipefail

root=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd -P)
temp=$(mktemp -d)
trap 'rm -rf -- "$temp"' EXIT

die() { printf 'Échec : %s\n' "$*" >&2; exit 1; }
git_() { git -c user.name=Test -c user.email=test@example.invalid -c commit.gpgsign=false \
    -c core.hooksPath=/dev/null "$@"; }

fixture="$temp/repo"
mkdir -p -- "$fixture/scripts" "$fixture/apps/desktop/src-tauri" "$temp/keys" "$temp/release"
cp -- "$root/scripts/sign-release.sh" "$root/scripts/build-portable-windows-from-wsl.sh" "$fixture/scripts/"
public="$fixture/apps/desktop/src-tauri/update-public-key.txt"
printf 'absente\n' > "$public"
git init -q "$fixture"
sign="$fixture/scripts/sign-release.sh"

password=$(od -An -N16 -tx1 /dev/urandom | tr -d ' \n')
# The password reaches openssl through a descriptor, never a command line.
run() { SIGN_RELEASE_TEST_PASS_FD=3 bash "$sign" "$@" 3< <(printf '%s\n' "$password"); }
refused() {
    local expected=$1
    shift
    ! "$@" > "$temp/output" 2>&1 || die "accepté : $expected"
    [[ $(< "$temp/output") == *"$expected"* ]] || die "message attendu « $expected » : $(< "$temp/output")"
}

# Key creation.
key="$temp/keys/release.key"
run creer-cle "$key" > "$temp/created" 2>&1
[[ $(head -n 1 "$key") == '-----BEGIN ENCRYPTED PRIVATE KEY-----' ]] || die "clé non chiffrée"
[[ $(stat -c %a "$key") == 600 ]] || die "droits de la clé"
[[ $(< "$temp/created") != *'PRIVATE KEY'* ]] || die "clé privée affichée"
hex=$(tail -n 1 "$temp/created")
[[ $hex =~ ^[0-9a-f]{64}$ ]] || die "clé publique"
trace=$(SIGN_RELEASE_TEST_PASS_FD=3 bash -x "$sign" creer-cle "$temp/keys/traced.key" \
    3< <(printf '%s\n' "$password") 2>&1)
[[ $trace != *'PRIVATE KEY'* && $trace != *"$password"* ]] || die "secret tracé"

cp -- "$key" "$temp/keys/before"
refused 'existe déjà' run creer-cle "$key"
cmp -s -- "$key" "$temp/keys/before" || die "clé écrasée"
ln -s "$temp/keys/absent" "$temp/keys/link"
refused 'existe déjà' run creer-cle "$temp/keys/link"
[[ ! -e $temp/keys/absent ]] || die "lien suivi"
refused 'hors du dépôt' run creer-cle "$fixture/private.key"
refused 'hors du dépôt' run creer-cle "$fixture/scripts/../private.key"
ln -s "$fixture/scripts" "$temp/keys/into-repo"
refused 'hors du dépôt' run creer-cle "$temp/keys/into-repo/private.key"
git_ -C "$fixture" commit -qm 'Fixture' --allow-empty
git_ -C "$fixture" worktree add -q "$temp/other-worktree"
refused 'hors du dépôt' run creer-cle "$temp/other-worktree/private.key"
[[ -z $(find "$fixture" "$temp/other-worktree" -name private.key) ]] || die "clé écrite dans le dépôt"

# Signature.
zip="$temp/release/PseudoCraft-1.2.3-Windows-x64.zip"
printf 'fake archive\n' > "$zip"
json="$temp/release/PseudoCraft-1.2.3-update.json"
refused 'clé publique valide' run signer "$zip" "$key"
printf '%s\n' "$(printf '0%.0s' {1..64})" > "$public"
refused 'ne correspond pas à la clé publique' run signer "$zip" "$key"
[[ $(ls -A "$temp/release") == "${zip##*/}" ]] || die "reste après un refus"
printf '%s\n' "$hex" > "$public"
password_kept=$password
password=wrong-password
refused 'Signature impossible' run signer "$zip" "$key"
password=$password_kept
[[ $(ls -A "$temp/release") == "${zip##*/}" ]] || die "reste après un mot de passe faux"
cp -- "$zip" "$temp/release/other.zip"
refused 'Nom attendu' run signer "$temp/release/other.zip" "$key"
cp -- "$zip" "$temp/release/PseudoCraft-01.2.3-Windows-x64.zip"
refused 'Nom attendu' run signer "$temp/release/PseudoCraft-01.2.3-Windows-x64.zip" "$key"
rm -- "$temp/release/other.zip" "$temp/release/PseudoCraft-01.2.3-Windows-x64.zip"

run signer "$zip" "$key" > "$temp/output" 2>&1
hash=$(sha256sum < "$zip")
printf '{"schema":1,"product":"PseudoCraft","version":"1.2.3","file":"PseudoCraft-1.2.3-Windows-x64.zip","size":13,"sha256":"%s"}' \
    "${hash%% *}" > "$temp/expected"
cmp -- "$temp/expected" "$json" || die "description"
[[ $(stat -c %s "$json.sig") == 64 ]] || die "taille de la signature"
[[ $(find "$temp/release" -mindepth 1 | wc -l) == 3 ]] || die "fichiers inattendus"

# Verification needs no private key or password.
bash "$sign" verifier "$zip" > "$temp/output"
printf 'x' >> "$zip"
refused 'ne correspond pas à ce ZIP' bash "$sign" verifier "$zip"
printf 'fake archive\n' > "$zip"
cp -- "$json" "$temp/json"
printf ' ' >> "$json"
refused 'ne correspond pas à la clé publique' bash "$sign" verifier "$zip"
cp -- "$temp/json" "$json"
truncate -s 63 "$json.sig"
refused 'Signature invalide' bash "$sign" verifier "$zip"
refused 'Usage : ' bash "$sign" signer "$zip"
refused 'Usage : ' bash "$sign"

# A release build requires the public key.
for file in scripts/build-portable-windows.ps1 scripts/select-windows-build-tools.ps1 \
    crates/pdfium-worker/Cargo.toml crates/windows-sandbox/Cargo.toml \
    tools/m3b/pack-windows-portable.ps1 tools/m3b/collect-distribution-notices.py \
    tools/m3b/build-windows-prerequisites.ps1 tools/m3b/inspect-windows-imports.ps1; do
    mkdir -p -- "$fixture/${file%/*}"
    : > "$fixture/$file"
done
printf '  "version": "1.2.3",\n' > "$fixture/apps/desktop/src-tauri/tauri.conf.json"
mkdir -p -- "$temp/bin" "$temp/windows"
cat > "$temp/bin/wslpath" <<'STUB'
#!/usr/bin/env bash
case "$1" in
    -u) printf '%s\n' "$RELEASE_TEST_TEMP/windows" ;;
    *) printf '%s\n' 'C:\Fake' ;;
esac
STUB
cat > "$temp/bin/pwsh.exe" <<'STUB'
#!/usr/bin/env bash
if [[ $3 == -Command ]]; then
    printf 'C:\\Fake\\\r\n'
    exit
fi
: > "$RELEASE_TEST_TEMP/built"
exit 1
STUB
chmod +x -- "$temp/bin/wslpath" "$temp/bin/pwsh.exe"
release() {
    git_ -C "$fixture" add -A
    git_ -C "$fixture" commit -qm 'Fixture' --allow-empty
    RELEASE_TEST_TEMP="$temp" PATH="$temp/bin:$PATH" WSL_DISTRO_NAME=Test \
        bash "$fixture/scripts/build-portable-windows-from-wsl.sh" --names --release
}
for content in 'absente' '' "${hex:1}" "${hex}0" "${hex^^}" "$hex"$'\n'"$hex"; do
    printf '%s\n' "$content" > "$public"
    refused 'clé publique de mise à jour' release
done
rm -- "$public"
refused 'clé publique de mise à jour' release
[[ ! -e $temp/built ]] || die "build lancé sans clé"
printf '%s\n' "$hex" > "$public"
refused 'Le build Windows a échoué' release
[[ -e $temp/built ]] || die "build non lancé avec une clé"

# The trial feature of the update cannot reach a published version: no build
# script or configuration names it, and no other feature enables it.
! grep -q 'update-trial' "$root"/scripts/build-portable-windows* \
    "$root"/apps/desktop/src-tauri/tauri*.conf.json "$root"/apps/desktop/package.json ||
    die "update-trial nommé par le build"
manifest="$root/apps/desktop/src-tauri/Cargo.toml"
[[ $(grep -c 'update-trial' "$manifest") == 1 ]] || die "update-trial activé par une autre fonction"
grep -qx 'update-trial = \["experimental"\]' "$manifest" || die "fonction update-trial"

printf 'Tests de la signature des releases réussis.\n'
