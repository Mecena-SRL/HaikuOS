#!/usr/bin/env bash
# Programmi Linux x86 su ARM64 in QEMU: `apps/x86arm` in EL0 li interpreta, il kernel non traduce nulla.
# Serve: rustup target add aarch64-unknown-none-softfloat
set -uo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
# Senza virgola mobile: il kernel non salva quei registri per quest'app.
(cd "$ROOT/../apps/x86arm" && RUSTFLAGS="-C relocation-model=static" cargo build --release --target aarch64-unknown-none-softfloat) || exit 1
cd "$ROOT"
X86ARM="$ROOT/../apps/x86arm/target/aarch64-unknown-none-softfloat/release/x86arm" cargo build --release --features x86 || exit 1
LOG=build-serial-x86.log
# I quattro thread sono cento milioni di istruzioni interpretate dentro un processore emulato: ci vuole qualche minuto.
qemu-system-aarch64 -M virt -cpu cortex-a72 -smp 2 -m 256M -nographic \
  -kernel target/aarch64-unknown-none/release/haiku-arm64 </dev/null > "$LOG" 2>&1 &
QEMU=$!
for _ in $(seq "${ATTESA:-550}"); do
  grep -q "programmi Linux x86 su ARM64\|ERRORE. programmi x86" "$LOG" && break
  sleep 1
done
kill "$QEMU" 2>/dev/null
cat "$LOG"
grep -q "\[ok\] programmi Linux x86 su ARM64" "$LOG" && echo OK
