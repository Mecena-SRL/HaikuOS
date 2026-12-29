#!/bin/sh
# Confronta `a64` con qemu-aarch64: ./prova.sh [quante] [seme]. Servono qemu-user e `rustup target add aarch64-unknown-linux-musl`.
set -e
cd "$(dirname "$0")"
CARGO_TARGET_AARCH64_UNKNOWN_LINUX_MUSL_LINKER=rust-lld cargo build -q --release --target aarch64-unknown-linux-musl
cargo build -q --release
target/release/confronto "${1:-100000}" "${2:-1}" target/aarch64-unknown-linux-musl/release/confronto
