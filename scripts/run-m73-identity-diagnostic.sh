#!/usr/bin/env bash
# The build and pinned assets must have been provisioned beforehand.
set -euo pipefail
root=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)
exec cargo run --manifest-path "$root/Cargo.toml" --locked --offline --release -q \
  -p gliner-bench --features identity-diagnostics --bin m73-identity-diagnostic -- "$@"
