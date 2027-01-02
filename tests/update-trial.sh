#!/usr/bin/env bash
# Tests scripts/update-trial.sh with a fake archive and a throwaway key.
set -euo pipefail

root=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd -P)
script="$root/scripts/update-trial.sh"
temp=$(mktemp -d)
server=
stop() { [[ -z $server ]] || { kill "$server" 2>/dev/null; wait "$server" 2>/dev/null; } || true; server=; }
trap 'stop; rm -rf -- "$temp"' EXIT

die() { printf 'Échec : %s\n' "$*" >&2; exit 1; }
refused() {
    local expected=$1
    shift
    ! "$@" > "$temp/output" 2>&1 || die "accepté : $expected"
    [[ $(< "$temp/output") == *"$expected"* ]] || die "message attendu « $expected » : $(< "$temp/output")"
}
before=$(git -C "$root" status --porcelain)

refused 'hors du dépôt' bash "$script" cle "$root/tests"
[[ ! -e $root/tests/essai.key ]] || die "clé écrite dans le dépôt"
bash "$script" cle "$temp/trial" > "$temp/created"
key=$(tail -n 1 "$temp/created")
[[ $key =~ ^[0-9a-f]{64}$ ]] || die "clé publique"
[[ $(stat -c %a "$temp/trial/essai.key") == 600 ]] || die "droits de la clé"
[[ $(< "$temp/created") != *'PRIVATE KEY'* ]] || die "clé privée affichée"
refused 'contient déjà' bash "$script" cle "$temp/trial"

zip="$temp/PseudoCraft-1.3.0-Windows-x64.zip"
head -c 300000 /dev/urandom > "$zip"
refused 'Nom attendu' bash "$script" servir "$temp/trial" "$temp/trial/essai.key"
refused 'Créez d’abord' bash "$script" servir "$temp/empty" "$zip"
refused 'Usage : ' bash "$script" servir "$temp/trial" "$zip" --lent --hors-ligne

port=$((20000 + RANDOM % 20000))
base="http://127.0.0.1:$port"
files="$base/XavBertrand/pseudocraft/releases/download/v1.3.0"
start() {
    stop
    bash "$script" servir "$temp/trial" "$zip" --port "$port" "$@" > "$temp/server" 2>&1 &
    server=$!
    for _ in $(seq 50); do
        (exec 3<> "/dev/tcp/127.0.0.1/$port") 2>/dev/null && return
        sleep 0.1
    done
    die "serveur non démarré : $(< "$temp/server")"
}
get() { curl --noproxy '*' -sS --fail --path-as-is --max-time 120 "$@"; }
verified() {
    local der="302a300506032b6570032100$key"
    printf '%b' "$(printf '%s' "$der" | sed 's/../\\x&/g')" > "$temp/public.der"
    openssl pkeyutl -verify -pubin -keyform DER -inkey "$temp/public.der" -rawin \
        -in "$temp/update.json" -sigfile "$temp/update.json.sig" >/dev/null 2>&1
}
fetch() {
    get -o "$temp/list" "$base/repos/XavBertrand/pseudocraft/releases?per_page=100"
    get -o "$temp/zip" "$files/${zip##*/}"
    get -o "$temp/update.json" "$files/PseudoCraft-1.3.0-update.json"
    get -o "$temp/update.json.sig" "$files/PseudoCraft-1.3.0-update.json.sig"
}

start
fetch
[[ $(< "$temp/list") == *'"tag_name": "v1.3.0"'* ]] || die "liste"
cmp -s -- "$zip" "$temp/zip" || die "ZIP"
verified || die "signature"
hash=$(sha256sum < "$zip")
[[ $(< "$temp/update.json") == *"\"size\":300000,\"sha256\":\"${hash%% *}\""* ]] || die "description"
for other in / /essai.key "/XavBertrand/pseudocraft/releases/download/v1.3.0/../essai.key" \
    "/XavBertrand/pseudocraft/releases/download/v1.3.0/essai.key" /etc/hostname; do
    [[ $(curl --noproxy '*' -s --path-as-is -o /dev/null -w '%{http_code}' "$base$other") == 404 ]] ||
        die "servi : $other"
done
# This machine only.
address=$(hostname -I 2>/dev/null | awk '{print $1}')
[[ -z $address ]] || ! curl --noproxy '*' -s --max-time 3 -o /dev/null "http://$address:$port/" ||
    die "serveur joignable hors de la boucle locale"

start --zip-altere
fetch
[[ $(stat -c %s "$temp/zip") == 300000 ]] && ! cmp -s -- "$zip" "$temp/zip" || die "ZIP non altéré"
verified || die "signature avec ZIP altéré"

start --signature-fausse
fetch
cmp -s -- "$zip" "$temp/zip" || die "ZIP"
! verified || die "signature non faussée"

start --hors-ligne
! get -o /dev/null "$base/repos/XavBertrand/pseudocraft/releases?per_page=100" 2>/dev/null || die "en ligne"

start --lent
began=$SECONDS
get -o "$temp/zip" "$files/${zip##*/}"
(( SECONDS - began >= 30 )) || die "téléchargement trop rapide"
cmp -s -- "$zip" "$temp/zip" || die "ZIP lent"
stop

[[ $(git -C "$root" status --porcelain) == "$before" ]] || die "dépôt modifié"
printf 'Tests de l’essai de mise à jour réussis.\n'
