#!/usr/bin/env bash
# Immagine da copiare sulla scheda SD del Raspberry Pi (partizione di boot, accanto al firmware).
# Uso: scripts/kernel8.sh [pi4]
set -euo pipefail
cd "$(dirname "$0")/.."
cargo build --release ${1:+--features $1}
llvm-objcopy -O binary target/aarch64-unknown-none/release/haiku-rpi kernel8.img
echo "kernel8.img pronto ($(stat -c %s kernel8.img) byte)"
