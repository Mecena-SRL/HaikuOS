#!/usr/bin/env bash
# Prova della ISO come in UTM (Mac, QEMU): virtio-gpu con accelerazione 3D (virgl), senza VGA.
# Richiede build/haikuos.iso (scripts/mkiso.sh). Senza schermo usa Xvfb (xvfb-run) e Mesa.
# Controlla il seriale: driver GPU, 3D, scrivania, fusion GPU+CPU. Esce con 1 se manca un segno.
set -uo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"
LOG=build/iso_gl_serial.log
rm -f "$LOG"

run() {
  timeout 60 qemu-system-x86_64 -cdrom build/haikuos.iso -m 512M \
    -vga none -device virtio-gpu-gl-pci -display gtk,gl=on -no-reboot \
    -serial file:"$LOG" >/dev/null 2>&1
}
if [ -n "${DISPLAY:-}" ]; then run; else xvfb-run -a bash -c "$(declare -f run); LOG=$LOG; run"; fi

echo "--- verifica ---"
fail=0
check() { if grep -qF "$1" "$LOG"; then echo "OK    $1"; else echo "FALLITO $1"; fail=1; fi; }
check "virtio-gpu 3D: contesto virgl"
check "virtio-gpu: schermo legato al buffer di lavoro"
check "scrivania configurata"
check "[desk] fotogramma"
check "[fusion] GPU + CPU:"
if grep -qE "PANIC|ECCEZIONE" "$LOG"; then echo "FALLITO PANIC o eccezione"; fail=1; else echo "OK    nessun PANIC"; fi
exit $fail
