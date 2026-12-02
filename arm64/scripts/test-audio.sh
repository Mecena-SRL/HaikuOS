#!/usr/bin/env bash
# Audio su QEMU virt: virtio-sound con backend wav. Verifica seriale e campioni non nulli nel file.
set -uo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"
cargo build --release || exit 1
LOG=build-audio.log
WAV=$(mktemp -u /tmp/audio-XXXX.wav)
rm -f "$LOG"
timeout 20 qemu-system-aarch64 -M virt -cpu cortex-a72 -m 128M -display none \
  -serial "file:$LOG" \
  -kernel target/aarch64-unknown-none/release/haiku-arm64 \
  -global virtio-mmio.force-legacy=false \
  -audiodev wav,id=snd0,path="$WAV" \
  -device virtio-sound-device,audiodev=snd0,bus=virtio-mmio-bus.0 > /dev/null 2>&1 &
QPID=$!
sleep 6
kill $QPID 2>/dev/null; wait $QPID 2>/dev/null
echo "--- seriale ---"; cat "$LOG"
fail=0
for pat in "virtio-sound: 40 blocchi audio inviati"; do
  if grep -qE "$pat" "$LOG"; then echo "OK    $pat"; else echo "FALLITO $pat"; fail=1; fi
done
# Campioni: dopo l'intestazione WAV (44 byte) deve esserci segnale, non silenzio.
if [ -s "$WAV" ] && python3 -c "
import sys
d=open(sys.argv[1],'rb').read()[44:]
sys.exit(0 if any(d) else 1)" "$WAV"; then echo "OK    campioni non nulli in $WAV"; else echo "FALLITO campioni (silenzio o file assente)"; fail=1; fi
rm -f "$WAV"
exit $fail
