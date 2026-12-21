#!/usr/bin/env bash
# Raspberry Pi 3 emulato (QEMU raspi3b): console sulla mini UART, modulo SIM7600 finto sulla PL011.
set -uo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"
cargo build --release --features prova-modem || exit 1
LOG=build-rpi.log
SOCK=$(mktemp -u /tmp/modem-XXXX.sock)
QMP=$(mktemp -u /tmp/qmp-XXXX.sock)
PPM=$(mktemp -u /tmp/schermo-XXXX.ppm)
rm -f "$LOG"
python3 scripts/modem-finto.py "$SOCK" 2> build-rpi-modem.log &
MPID=$!
for _ in $(seq 50); do [ -S "$SOCK" ] && break; sleep 0.1; done
timeout 40 qemu-system-aarch64 -M raspi3b -display none \
  -kernel target/aarch64-unknown-none/release/haiku-rpi \
  -serial "unix:$SOCK" -serial "file:$LOG" -qmp "unix:$QMP,server=on,wait=off" > /dev/null 2>&1 &
QPID=$!
for _ in $(seq 300); do grep -q "\[schermo\] Posizione con fix" "$LOG" 2>/dev/null && break; sleep 0.1; done
python3 - "$QMP" "$PPM" <<'PY2'
import json, socket, sys
s = socket.socket(socket.AF_UNIX); s.connect(sys.argv[1]); f = s.makefile('rw'); f.readline()
for c in ({"execute": "qmp_capabilities"}, {"execute": "screendump", "arguments": {"filename": sys.argv[2]}}):
    f.write(json.dumps(c) + "\n"); f.flush(); f.readline()
PY2
for _ in $(seq 300); do grep -q "\[prova\] fine" "$LOG" 2>/dev/null && break; sleep 0.1; done
kill $QPID $MPID 2>/dev/null; wait $QPID $MPID 2>/dev/null
rm -f "$SOCK" "$QMP"
echo "--- console ---"; cat "$LOG"
echo "--- modem ---"; cat build-rpi-modem.log
fail=0
for atteso in "\[radio\] Registered(Home)" "\[gps\] 454598000 91855000" "\[sms\] inviato" \
    "\[voce\] in corso" "\[voce\] fine" "\[sms\] da +393339876543: Ciao HaikuOS!" "\[voce\] squillo da +39021234" \
    "\[imu\] assente" "\[fm\] assente" "\[schermo\] 480x800"; do
  if grep -q "$atteso" "$LOG"; then echo "OK      $atteso"; else echo "FALLITO $atteso"; fail=1; fi
done
grep -q "AT: AT+CSDVC=1;+CLVL=4" build-rpi-modem.log && echo "OK      audio della chiamata in cuffia" || { echo "FALLITO audio della chiamata"; fail=1; }
grep -q "SMS: Ciao dal Raspberry Pi" build-rpi-modem.log && echo "OK      testo SMS al modem" || { echo "FALLITO testo SMS al modem"; fail=1; }
# Schermata della posizione: sfondo T0 e punto della traccia in accento T2.
python3 - "$PPM" <<'PY2' || fail=1
import sys
d = open(sys.argv[1], 'rb').read()
p = d.split(b'\n', 3); w, h = map(int, p[1].split()); px = p[3]
at = lambda x, y: tuple(px[(y * w + x) * 3:(y * w + x) * 3 + 3])
ok1 = (w, h) == (480, 800) and at(4, 4) == (0x10, 0x21, 0x39)
ok2 = any(px[i:i + 3] == bytes((0xDE, 0x7B, 0x63)) for i in range(0, len(px), 3))
print(("OK      " if ok1 else "FALLITO ") + f"schermo {w}x{h}, sfondo {at(4, 4)}")
print(("OK      " if ok2 else "FALLITO ") + "punto della traccia GPS disegnato")
sys.exit(not (ok1 and ok2))
PY2
rm -f "$PPM"
exit $fail
