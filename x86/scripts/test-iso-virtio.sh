#!/usr/bin/env bash
# Prova la ISO UEFI con OVMF e virtio-gpu; VIRGL=1 aggiunge il controllo 3D.
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"
ISO="$ROOT/build/haikuos.iso"
LOG="$ROOT/build/iso_virtio_serial.log"
ERR="$ROOT/build/iso_virtio_qemu.log"
CODE=${OVMF_CODE:-/usr/share/OVMF/OVMF_CODE_4M.fd}
VARS=${OVMF_VARS:-/usr/share/OVMF/OVMF_VARS_4M.fd}
LIMIT=${BOOT_TIMEOUT:-180}

if [[ ! -s "$ISO" ]]; then echo "ISO mancante: esegui x86/scripts/mkiso.sh" >&2; exit 1; fi
if [[ ! -r "$CODE" || ! -r "$VARS" ]]; then
    echo "OVMF mancante: installa ovmf o indica OVMF_CODE e OVMF_VARS della stessa versione." >&2
    exit 1
fi

VARS_COPY="$(mktemp)"
trap 'rm -f -- "$VARS_COPY"' EXIT
cp "$VARS" "$VARS_COPY"
GPU=virtio-gpu-pci
DISPLAY_ARGS=(-display none)
WRAPPER=()
if [[ ${VIRGL:-0} == 1 ]]; then
    GPU=virtio-gpu-gl-pci
    DISPLAY_ARGS=(-display gtk,gl=on)
    if [[ -z ${DISPLAY:-} && -z ${WAYLAND_DISPLAY:-} ]]; then WRAPPER=(xvfb-run -a); fi
fi

rm -f -- "$LOG" "$ERR"
timeout "$LIMIT" "${WRAPPER[@]}" qemu-system-x86_64 \
    -machine q35 -m 512M -vga none -device "$GPU" "${DISPLAY_ARGS[@]}" \
    -drive "if=pflash,format=raw,unit=0,readonly=on,file=$CODE" \
    -drive "if=pflash,format=raw,unit=1,file=$VARS_COPY" \
    -boot order=d -cdrom "$ISO" -no-reboot -serial "file:$LOG" >"$ERR" 2>&1 &
PID=$!
# Senza dischi la ISO apre l'installazione: da lì in poi non c'è altro da guardare.
while kill -0 "$PID" 2>/dev/null && ! grep -Eqs '\[ok\] installazione aperta|\[PANIC\]|\[ECCEZIONE\]' "$LOG"; do sleep 1; done
kill "$PID" 2>/dev/null || true
wait "$PID" 2>/dev/null || true
if [[ ! -s "$LOG" ]]; then cat "$ERR" >&2; echo "Log seriale vuoto: $LOG" >&2; exit 1; fi

fail=0
check() {
    if grep -Fq -- "$1" "$LOG"; then printf 'OK      %s\n' "$1"
    else printf 'FALLITO %s\n' "$1"; fail=1; fi
}
check "[ok] virtio-gpu: schermo legato al buffer di lavoro"
check "[mk] schermo pronto"
check "[ok] installazione aperta"
if [[ ${VIRGL:-0} == 1 ]]; then check "[ok] virtio-gpu 3D: contesto virgl"; fi
if grep -Eq '\[PANIC\]|\[ECCEZIONE\]' "$LOG"; then echo "FALLITO: panic o eccezione"; fail=1; fi
printf 'Seriale: %s\nMessaggi QEMU: %s\n' "$LOG" "$ERR"
exit "$fail"
