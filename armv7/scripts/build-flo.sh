#!/usr/bin/env bash
# boot.img per Nexus 7 2013: build/haikuos-flo.img. Prova: docs/nexus7.md.
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"
cargo build --release --features flo --target-dir target/flo
mkdir -p build
ELF=target/flo/armv7a-none-eabihf/release/haiku-armv7
llvm-objcopy -O binary "$ELF" build/haikuos-flo.bin 2>/dev/null || rust-objcopy -O binary "$ELF" build/haikuos-flo.bin
python3 scripts/mkboot.py build/haikuos-flo.bin build/haikuos-flo.img
