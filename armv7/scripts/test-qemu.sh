#!/usr/bin/env bash
# Build ARMv7 (32 bit) e avvio headless su QEMU virt con Cortex-A15 e Cortex-A7 (telefoni vecchi).
set -uo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"
cargo build --release || exit 1
fail=0
for cpu in cortex-a15 cortex-a7; do
  LOG=build-$cpu.log
  timeout 5 qemu-system-arm -M virt -cpu $cpu -m 128M -nographic \
    -kernel target/armv7a-none-eabihf/release/haiku-armv7 > "$LOG" 2>&1
  echo "--- $cpu ---"
  for pat in "kernel ARMv7 \(32 bit\)" "vettori: istruzione non definita gestita e ripresa" "timer generico: [0-9]+ Hz" \
    "MMU attiva" "heap: byte liberi" "canale mk: code condivise" "monolite: quote, riserva 10%" "sandbox app: minimo" "ARMv7 pronto"; do
    if grep -qE "$pat" "$LOG"; then echo "OK    $pat"; else echo "FALLITO $pat"; fail=1; fi
  done
  if grep -qE "ERRORE|PANIC" "$LOG"; then echo "FALLITO errore in $LOG"; fail=1; fi
done
exit $fail
