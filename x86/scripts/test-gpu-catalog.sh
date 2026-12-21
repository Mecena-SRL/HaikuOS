#!/usr/bin/env bash
# Sette schede video diverse nella stessa macchina: il kernel le deve nominare tutte (docs/gpu-famiglie.md).
set -uo pipefail
cd "$(dirname "$0")/.."
LOG=build/gpu-catalog.log
rm -f "$LOG"
timeout 90 qemu-system-x86_64 -smp 2 -m 256M -display none -no-reboot -serial "file:$LOG" \
  -drive file=build/haikuos.img,format=raw,if=ide,snapshot=on \
  -device VGA,vgamem_mb=64 -device virtio-gpu-pci -device bochs-display -device qxl -device secondary-vga \
  -device ati-vga -device ati-vga,model=rv100 &
PID=$!
for _ in $(seq 1 170); do
  kill -0 "$PID" 2>/dev/null || break
  grep -qF -e "[profilo] impronta" -e "[ECCEZIONE]" -e "[PANIC]" "$LOG" 2>/dev/null && break
  sleep 0.5
done
kill "$PID" 2>/dev/null
wait "$PID" 2>/dev/null
grep -aF "[profilo] gpu" "$LOG"
fail=0
for pat in "QEMU Bochs e VGA standard" "QEMU virtio-gpu" "Red Hat QXL" "ATI Rage 128" "ATI RV100 (R100 e R200"; do
  if grep -aqF "[profilo] gpu $pat" "$LOG"; then echo "OK    $pat"; else echo "FALLITO $pat"; fail=1; fi
done
exit $fail
