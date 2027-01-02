#!/usr/bin/env bash
# Tries the update without publishing anything: a throwaway key, and a server on
# this machine which answers as GitHub would. Only a build made with
# `build-portable-windows-from-wsl.sh --update-trial` asks it.
#
# Nothing is written in the repository: the key and the signed description stay
# in the folder given.
set -euo pipefail

# fail, outside_repository and describe.
source "$(dirname -- "${BASH_SOURCE[0]}")/sign-release.sh"

usage() {
    fail "Usage : ${0##*/} cle <dossier> | servir <dossier> <zip> [--port N] [--hors-ligne|--zip-altere|--signature-fausse|--lent]"
}

# The folder, resolved, refused inside the repository. Sets `folder`.
trial_folder() {
    mkdir -p -- "$1" || fail "Impossible de créer le dossier d’essai."
    folder=$(cd -- "$1" && pwd -P) || fail "Dossier d’essai introuvable."
    outside_repository "$folder" || fail "Le dossier d’essai doit rester hors du dépôt."
}

public_key() {
    openssl pkey -in "$folder/essai.key" -pubout -outform DER | od -An -v -tx1 | tr -d ' \n' | tail -c 64
}

create_trial_key() {
    trial_folder "$1"
    [[ ! -e $folder/essai.key && ! -L $folder/essai.key ]] ||
        fail "Ce dossier contient déjà une clé d’essai."
    # Throwaway: no password. umask keeps it to this account.
    openssl genpkey -algorithm ed25519 -out "$folder/essai.key" || fail "Impossible de créer la clé."
    printf 'Clé d’essai, à ne jamais publier : %s/essai.key\nClé publique d’essai :\n%s\n' \
        "$folder" "$(public_key)"
}

serve() {
    local zip port=8765 mode=normal
    trial_folder "$1"
    zip=$2
    shift 2
    while (($#)); do
        case $1 in
            --port)
                (( $# >= 2 )) && [[ $2 =~ ^[1-9][0-9]{0,4}$ ]] && (( $2 <= 65535 )) || usage
                port=$2
                shift
                ;;
            --hors-ligne | --zip-altere | --signature-fausse | --lent)
                [[ $mode == normal ]] || usage
                mode=${1#--}
                ;;
            *) usage ;;
        esac
        shift
    done
    [[ -f $folder/essai.key ]] || fail "Créez d’abord la clé d’essai : ${0##*/} cle <dossier>."
    command -v python3 >/dev/null || fail "Outil introuvable : python3."
    describe "$zip" > "$folder/update.json"
    openssl pkeyutl -sign -rawin -inkey "$folder/essai.key" \
        -in "$folder/update.json" -out "$folder/update.json.sig" || fail "Signature impossible."
    printf 'ESSAI de mise à jour, version %s, mode %s.\n' "$version" "$mode"
    printf 'Origine : http://127.0.0.1:%s\nClé publique : %s\nCtrl+C pour arrêter.\n' "$port" "$(public_key)"
    # -I: nothing is imported from the current folder or the environment.
    exec python3 -I -u - "$port" "$mode" "$version" "$zip" \
        "$folder/update.json" "$folder/update.json.sig" <<'PYTHON'
import json
import sys
import time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

port, mode, version, zip_path, json_path, signature_path = sys.argv[1:]


def read(path):
    with open(path, "rb") as source:
        return source.read()


def flipped(data, at):
    return data[:at] + bytes([data[at] ^ 1]) + data[at + 1 :]


archive, description, signature = read(zip_path), read(json_path), read(signature_path)
if mode == "zip-altere":
    archive = flipped(archive, len(archive) // 2)
if mode == "signature-fausse":
    signature = flipped(signature, 0)

zip_name = f"PseudoCraft-{version}-Windows-x64.zip"
json_name = f"PseudoCraft-{version}-update.json"
names = [zip_name, json_name, f"{json_name}.sig"]
releases = [{"tag_name": f"v{version}", "draft": False, "prerelease": False,
             "assets": [{"name": name} for name in names]}]
base = f"/XavBertrand/pseudocraft/releases/download/v{version}/"
# Exact paths only: nothing is ever read from a requested name.
files = {
    "/repos/XavBertrand/pseudocraft/releases?per_page=100": json.dumps(releases).encode(),
    base + zip_name: archive,
    base + json_name: description,
    base + json_name + ".sig": signature,
}


class Handler(BaseHTTPRequestHandler):
    def do_GET(self):
        if mode == "hors-ligne":
            print("GET", self.path, "-> coupé")
            self.close_connection = True
            return
        body = files.get(self.path)
        if body is None:
            self.send_error(404)
            return
        self.send_response(200)
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        # Slow: the ZIP takes about a minute.
        step = len(body) // 240 + 1 if mode == "lent" and self.path.endswith(".zip") else len(body) or 1
        try:
            for start in range(0, len(body), step):
                self.wfile.write(body[start : start + step])
                if step < len(body):
                    time.sleep(0.25)
        except OSError:
            print("Interrompu par l’application.")


try:
    server = ThreadingHTTPServer(("127.0.0.1", int(port)), Handler)
except OSError as error:
    sys.exit(f"Erreur : port {port} indisponible ({error.strerror}).")
with server:
    try:
        server.serve_forever()
    except KeyboardInterrupt:
        pass
PYTHON
}

case "${1:-}" in
    cle) (( $# == 2 )) && [[ -n $2 ]] || usage; create_trial_key "$2" ;;
    servir) (( $# >= 3 )) && [[ -n $2 && -n $3 ]] || usage; shift; serve "$@" ;;
    *) usage ;;
esac
