#!/usr/bin/env bash
# boot.img per Nexus 7 2013: build/haikuos-flo.img. Prova: docs/nexus7.md.
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"
cargo build --release --features flo --target-dir target/flo
mkdir -p build
ELF=target/flo/armv7a-none-eabihf/release/haiku-armv7
llvm-objcopy -O binary "$ELF" build/haikuos-flo.bin 2>/dev/null || rust-objcopy -O binary "$ELF" build/haikuos-flo.bin
# I microcodici della GPU, non modificati e con la loro licenza (firmware/qcom/SOURCE.md): nel kernel non entrano.
tar --format=ustar --owner=0 --group=0 --numeric-owner --sort=name --mtime=@0 \
    -cf build/firmware-flo.tar -C ../firmware --exclude='*.md' qcom
python3 scripts/mkboot.py build/haikuos-flo.bin build/firmware-flo.tar build/haikuos-flo.img
