#!/usr/bin/env bash
# Raspberry Pi 3 emulato (QEMU raspi3b): console sulla mini UART, modulo SIM7600 finto sulla PL011.
set -uo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"
cargo build --release --features prova-modem || exit 1
LOG=build-rpi.log
SOCK=$(mktemp -u /tmp/modem-XXXX.sock)
rm -f "$LOG"
python3 scripts/modem-finto.py "$SOCK" 2> build-rpi-modem.log &
MPID=$!
for _ in $(seq 50); do [ -S "$SOCK" ] && break; sleep 0.1; done
timeout 40 qemu-system-aarch64 -M raspi3b -display none \
  -kernel target/aarch64-unknown-none/release/haiku-rpi \
  -serial "unix:$SOCK" -serial "file:$LOG" > /dev/null 2>&1 &
QPID=$!
for _ in $(seq 300); do grep -q "\[prova\] fine" "$LOG" 2>/dev/null && break; sleep 0.1; done
kill $QPID $MPID 2>/dev/null; wait $QPID $MPID 2>/dev/null
rm -f "$SOCK"
echo "--- console ---"; cat "$LOG"
echo "--- modem ---"; cat build-rpi-modem.log
fail=0
for atteso in "\[radio\] Registered(Home)" "\[gps\] 454598000 91855000" "\[sms\] inviato" \
    "\[voce\] in corso" "\[voce\] fine" "\[sms\] da +393339876543: Ciao HaikuOS!" "\[voce\] squillo da +39021234" \
    "\[imu\] assente" "\[fm\] assente"; do
  if grep -q "$atteso" "$LOG"; then echo "OK      $atteso"; else echo "FALLITO $atteso"; fail=1; fi
done
grep -q "SMS: Ciao dal Raspberry Pi" build-rpi-modem.log && echo "OK      testo SMS al modem" || { echo "FALLITO testo SMS al modem"; fail=1; }
exit $fail
