#!/usr/bin/env bash
# Tests scripts/sign-release.sh, the refusal of a release build without a
# public key, and that a release cannot be a trial of the update. Every key is a
# throwaway one, created in a temporary folder.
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
printf '%s\n' "$@" > "$RELEASE_TEST_TEMP/arguments"
# What the Windows build would read, in the copy it is given.
rm -rf -- "$RELEASE_TEST_TEMP/copy"
mkdir -p -- "$RELEASE_TEST_TEMP/copy"
cp -r -- apps Cargo.lock "$RELEASE_TEST_TEMP/copy/" 2>/dev/null
[[ -n ${RELEASE_TEST_ZIP:-} ]] || exit 1
mkdir -p target
printf 'fake archive\n' > "target/$RELEASE_TEST_ZIP"
STUB
chmod +x -- "$temp/bin/wslpath" "$temp/bin/pwsh.exe"
release() {
    git_ -C "$fixture" add -A
    git_ -C "$fixture" commit -qm 'Fixture' --allow-empty
    RELEASE_TEST_TEMP="$temp" PATH="$temp/bin:$PATH" WSL_DISTRO_NAME=Test \
        bash "$fixture/scripts/build-portable-windows-from-wsl.sh" --names --release "$@"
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

# The trial feature of the update cannot reach a published version.
[[ $(< "$temp/arguments") != *-Trial* ]] || die "une publication reçoit des options d’essai"
origin=http://127.0.0.1:8765
rm -- "$temp/built"
trial=(--update-trial "$origin" "$hex" --trial-version 1.3.0)
refused 'refuse --update-trial' release "${trial[@]}"
[[ ! -e $temp/built ]] || die "build lancé pour une publication d’essai"

# A trial changes the version in the copy only, in every file the build reads.
desktop="$fixture/apps/desktop"
printf '{\n  "version": "1.2.3",\n  "dependencies": {"x": "1.2.3"}\n}\n' > "$desktop/package.json"
printf '{\n  "version": "1.2.3",\n  "packages": {\n    "": {\n      "version": "1.2.3"\n    },\n    "x": {\n      "version": "1.2.3"\n    }\n  }\n}\n' \
    > "$desktop/package-lock.json"
printf '[package]\nname = "anonymapp"\nversion = "1.2.3"\n' > "$desktop/src-tauri/Cargo.toml"
printf 'name = "other"\nversion = "1.2.3"\n\nname = "anonymapp"\nversion = "1.2.3"\n' > "$fixture/Cargo.lock"
printf 'target/\n' > "$fixture/.gitignore"
git_ -C "$fixture" add -A
git_ -C "$fixture" commit -qm 'Fixture'
build() {
    RELEASE_TEST_TEMP="$temp" PATH="$temp/bin:$PATH" WSL_DISTRO_NAME=Test \
        bash "$fixture/scripts/build-portable-windows-from-wsl.sh" "$@"
}
RELEASE_TEST_ZIP=PseudoCraft-1.3.0-Windows-x64.zip build --names "${trial[@]}" > "$temp/output"
[[ $(< "$temp/output") == *'ESSAI DE MISE À JOUR — ne pas publier.'* ]] || die "essai non annoncé"
[[ -s $(echo "$fixture"/target/portable-windows/ESSAI-MISE-A-JOUR-1.3.0-*/PseudoCraft-1.3.0-Windows-x64.zip) ]] ||
    die "ZIP d’essai absent"
for expected in -TrialOrigin "$origin" -TrialKey "$hex" -TrialVersion 1.3.0; do
    grep -qxF -- "$expected" "$temp/arguments" || die "argument absent : $expected"
done
changed() { grep -c -- "$2" "$temp/copy/$1" || true; }
for check in 'apps/desktop/src-tauri/tauri.conf.json 1' 'apps/desktop/package.json 1' \
    'apps/desktop/package-lock.json 2' 'apps/desktop/src-tauri/Cargo.toml 1' 'Cargo.lock 1'; do
    read -r file count <<< "$check"
    [[ $(changed "$file" '1\.3\.0') == "$count" ]] || die "version d’essai dans $file"
done
[[ $(grep -A1 'anonymapp' "$temp/copy/Cargo.lock" | tail -n 1) == 'version = "1.3.0"' ]] ||
    die "mauvaise entrée de Cargo.lock"
[[ -z $(git -C "$fixture" status --porcelain) ]] || die "arbre de travail modifié par l’essai"

rm -- "$temp/built"
refused 'vont ensemble' build --names --update-trial "$origin" "$hex"
refused 'vont ensemble' build --names --trial-version 1.3.0
refused 'nécessite --names' build "${trial[@]}"
for bad in http://127.0.0.1 https://127.0.0.1:1 http://localhost:1 http://127.0.0.1:70000; do
    refused 'Origine d’essai' build --names --update-trial "$bad" "$hex" --trial-version 1.3.0
done
refused 'Clé publique d’essai' build --names --update-trial "$origin" "${hex:1}" --trial-version 1.3.0
refused 'Version d’essai' build --names --update-trial "$origin" "$hex" --trial-version 1.03.0
[[ ! -e $temp/built ]] || die "build lancé après un refus"

# No configuration names the feature, no other feature enables it, and the
# Windows script refuses it for a release before doing anything.
! grep -q 'update-trial' "$root"/apps/desktop/src-tauri/tauri*.conf.json "$root"/apps/desktop/package.json ||
    die "update-trial nommé par la configuration"
windows_build="$root/scripts/build-portable-windows.ps1"
grep -qF 'if ($ReleaseCommit) { throw "Une version publiée ne peut pas être une version' "$windows_build" ||
    die "le build Windows ne refuse pas l’essai d’une publication"
[[ $(grep -c 'update-trial' "$windows_build") == 1 ]] || die "update-trial ajouté à plusieurs endroits"
manifest="$root/apps/desktop/src-tauri/Cargo.toml"
[[ $(grep -c 'update-trial' "$manifest") == 1 ]] || die "update-trial activé par une autre fonction"
grep -qx 'update-trial = \["experimental"\]' "$manifest" || die "fonction update-trial"

printf 'Tests de la signature des releases réussis.\n'
