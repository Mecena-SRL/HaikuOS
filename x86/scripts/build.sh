#!/usr/bin/env bash
# Compila stage1, stage2 e kernel, poi crea build/haikuos.img.
# Requisiti: rustup (il resto di Rust lo scarica da sé), nasm, binutils (objcopy), python3.
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"
mkdir -p build

# Bersaglio nostro, con `core` compilato insieme al kernel (kernel/.cargo/config.toml).
(cd kernel && RUSTC_BOOTSTRAP=1 cargo build --release ${KERNEL_FEATURES:+--features "$KERNEL_FEATURES"})
nasm -f bin boot/stage1.asm -o build/stage1.bin
nasm -f bin boot/stage2.asm -o build/stage2.bin
objcopy -O binary kernel/target/x86_64-haikuos/release/haiku-kernel build/kernel.bin
python3 scripts/mkimage.py build/stage1.bin build/stage2.bin build/kernel.bin build/haikuos.img
