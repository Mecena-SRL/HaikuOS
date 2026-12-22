#!/usr/bin/env bash
# Firma il volume sigillato del sistema (docs/kintsugi.md): dai file di <cartella>/boot scrive
# <cartella>/boot/system.sig, che viaggia nello slot. Il seme Ed25519 (64 cifre) arriva da stdin.
# Uso: ... | bash scripts/mkseal.sh <build> <cartella>
set -euo pipefail
R="$(cd "$(dirname "$0")/../.." && pwd)"
SUM=$(cargo run -q --release --manifest-path "$R/apps/disks/Cargo.toml" --example impronta -- "$2" </dev/null)
cargo run -q --release --manifest-path "$R/devtools/Cargo.toml" --bin devtools -- seal "$1" "$SUM" "$2/boot/system.sig"
