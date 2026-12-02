#!/usr/bin/env bash
# Schermo su QEMU virt: ramfb + tablet. Il tocco arriva da QMP; lo schermo viene letto con screendump.
set -uo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"
cargo build --release || exit 1
LOG=build-display.log
PPM=$(mktemp -u /tmp/schermo-XXXX.ppm)
SOCK=$(mktemp -u /tmp/qmp-XXXX.sock)
rm -f "$LOG"
qemu-system-aarch64 -M virt -cpu cortex-a72 -m 128M -display none \
  -serial "file:$LOG" \
  -kernel target/aarch64-unknown-none/release/haiku-arm64 \
  -global virtio-mmio.force-legacy=false \
  -device ramfb \
  -device virtio-tablet-device,bus=virtio-mmio-bus.0 \
  -qmp "unix:$SOCK,server=on,wait=off" > /dev/null 2>&1 &
QPID=$!
python3 - "$SOCK" "$PPM" <<'PY'
import json, socket, sys, time
time.sleep(2.5)
s = socket.socket(socket.AF_UNIX); s.connect(sys.argv[1]); f = s.makefile('rw')
f.readline()
def cmd(execute, **args):
    f.write(json.dumps({"execute": execute, "arguments": args}) + "\n"); f.flush(); f.readline()
    time.sleep(0.4)
cmd("qmp_capabilities")
def send(ev): cmd("input-send-event", events=ev)
send([{"type":"abs","data":{"axis":"x","value":16000}},{"type":"abs","data":{"axis":"y","value":8000}},{"type":"btn","data":{"down":True,"button":"left"}}])
send([{"type":"abs","data":{"axis":"x","value":20000}}])
send([{"type":"btn","data":{"down":False,"button":"left"}}])
cmd("screendump", filename=sys.argv[2])
PY
sleep 1
kill $QPID 2>/dev/null; wait $QPID 2>/dev/null
echo "--- seriale ---"; cat "$LOG"
# Verifica dei pixel: punti del tocco (bianchi) e sfondo (scuro).
python3 - "$PPM" <<'PY'
import sys
d = open(sys.argv[1], 'rb').read()
parts = d.split(b'\n', 3)
w, h = map(int, parts[1].split())
px = parts[3]
def at(x, y):
    o = (y * w + x) * 3
    return tuple(px[o:o+3])
checks = [("tocco iniziale", 312, 117, (255,255,255)), ("tocco spostato", 390, 117, (255,255,255)), ("sfondo", 100, 100, (32,32,32))]
fail = 0
for name, x, y, want in checks:
    got = at(x, y)
    ok = got == want
    fail |= not ok
    print(("OK    " if ok else "FALLITO ") + f"{name} ({x},{y}) = {got}")
sys.exit(fail)
PY
fail=$?
rm -f "$SOCK" "$PPM"
exit $fail
