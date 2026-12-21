#!/usr/bin/env bash
# Pacchetto di aggiornamento (docs/aggiornamenti.md) da build/esp (dopo mkiso.sh):
# build/release/slot.tar (file dello slot) e manifest.txt firmato Ed25519.
# Uso: HAIKU_BUILD=N HAIKU_UPDATE_SEED=<64 cifre hex> bash scripts/mkrelease.sh
# Il seme è segreto: arriva solo dai secret di GitHub, mai nel repo né nei log.
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"
: "${HAIKU_BUILD:?manca HAIKU_BUILD}" "${HAIKU_UPDATE_SEED:?manca HAIKU_UPDATE_SEED}"
R=build/release; rm -rf "$R"; mkdir -p "$R"
tar --format=ustar --owner=0 --group=0 --numeric-owner --sort=name --mtime=@0 -cf "$R/slot.tar" \
    -C build/esp $(cd build/esp && find boot -maxdepth 1 -type f | sort)
echo "$HAIKU_UPDATE_SEED" | cargo run -q --release --manifest-path ../devtools/Cargo.toml --bin devtools -- \
    sign "$HAIKU_BUILD" "$R/slot.tar" > "$R/manifest.txt"
echo "release: build $HAIKU_BUILD, slot.tar $(stat -c %s "$R/slot.tar") byte"
