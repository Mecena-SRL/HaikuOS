#!/usr/bin/env bash
# Compila il kernel i686 (x86/kernel32) in build/kernel32.bin. Requisiti: rustup target i686-unknown-linux-gnu.
set -euo pipefail
cd "$(dirname "$0")/.."
mkdir -p build
(cd kernel32 && cargo build --release)
objcopy -O binary kernel32/target/i686-unknown-linux-gnu/release/haiku-kernel32 build/kernel32.bin
