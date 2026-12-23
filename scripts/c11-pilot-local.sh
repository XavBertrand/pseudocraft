#!/usr/bin/env bash
# Local research wrapper. Never builds Tauri/frontend and never syncs data.
set -euo pipefail
umask 077

usage() {
  cat >&2 <<'HELP'
Diagnostic et fiche privée :
  bash scripts/c11-pilot-local.sh audit SOURCE_TXT CAPTURE_JSON RAPPORT_JSON [FICHE_PRIVEE_JSON] GRAINE_HEX_64
Rejeu des décisions (aucun modèle ni inférence) :
  bash scripts/c11-pilot-local.sh scenario SOURCE_TXT CAPTURE_JSON SCENARIO_JSON RAPPORT_JSON [TRACE_PRIVEE_JSON] GRAINE_HEX_64
Comparaison stricte avec un scénario scellé sur un autre SHA :
  bash scripts/c11-pilot-local.sh scenario-from SOURCE_TXT CAPTURE_JSON SCENARIO_JSON RAPPORT_JSON GRAINE_HEX_64 SHA_REFERENCE
Précontrôle de compilation seul (ni dossier, ni modèle) :
  bash scripts/c11-pilot-local.sh build
HELP
  exit 2
}

mode=${1:-}; shift || usage
case "$mode:$#" in
  build:0|audit:4|audit:5|scenario:5|scenario:6|scenario-from:6) ;;
  *) usage ;;
esac
repo=$(git -C "$(dirname -- "${BASH_SOURCE[0]}")" rev-parse --show-toplevel)
sha=$(git -C "$repo" rev-parse --verify HEAD)
git -C "$repo" diff --quiet HEAD -- && git -C "$repo" diff --cached --quiet -- || {
  echo "Le code du banc doit être commité dans la copie locale avant mesure." >&2; exit 2;
}

cache="${XDG_CACHE_HOME:-$HOME/.cache}/pseudocraft-c11-pilot"
mkdir -p -- "$cache/bin"
export CARGO_TARGET_DIR="$cache/target/$sha"
export CARGO_INCREMENTAL=0
export C11_PILOT_BUILD_SHA="$sha"
# Keep artifacts isolated by arm SHA: no Cargo target sharing between
# local clones, even if source files have identical timestamps.
exec 9>"$cache/build.lock"
flock 9
cargo build --manifest-path "$repo/Cargo.toml" --locked --offline --release -p anonym-core \
  --features nemo-c11,nemo-replay,identity-diagnostics --example c11_pilot >&2
binary="$cache/bin/$sha"
staged=$(mktemp "$cache/bin/.c11-pilot.XXXXXXXX")
trap 'rm -f -- "$staged"' EXIT
cp -- "$CARGO_TARGET_DIR/release/examples/c11_pilot" "$staged"
chmod 0700 -- "$staged"
mv -f -- "$staged" "$binary"
flock -u 9
exec 9>&-
case "$mode" in
  build) printf 'Banc C11 seul compilé : %s\n' "$sha" ;;
  audit|scenario|scenario-from) exec "$binary" "$mode" "$@" "$sha" ;;
esac
