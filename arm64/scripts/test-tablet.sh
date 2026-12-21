#!/usr/bin/env bash
# Tablet su QEMU virt: schermo 1280x800 orizzontale, tocco mappato e disegnato. Build con `tablet`.
set -uo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"
cargo build --release --features tablet || exit 1
LOG=build-tablet-profilo.log
PPM=$(mktemp -u /tmp/tablet-XXXX.ppm)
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
python3 - "$SOCK" "$PPM" "$LOG" <<'PY'
import json, socket, sys, time
sock, ppm, log = sys.argv[1], sys.argv[2], sys.argv[3]
s = socket.socket(socket.AF_UNIX)
for _ in range(100):
    try: s.connect(sock); break
    except OSError: time.sleep(0.02)
f = s.makefile('rw')
f.readline()
def cmd(execute, **args):
    f.write(json.dumps({"execute": execute, "arguments": args}) + "\n"); f.flush(); f.readline()
    time.sleep(0.4)
cmd("qmp_capabilities")
for _ in range(300):  # attende il tablet nel kernel prima del tocco
    try:
        if "virtio-input: tablet trovato" in open(log, errors="replace").read(): break
    except FileNotFoundError: pass
    time.sleep(0.05)
cmd("input-send-event", events=[{"type":"abs","data":{"axis":"x","value":16000}},{"type":"abs","data":{"axis":"y","value":8000}},{"type":"btn","data":{"down":True,"button":"left"}}])
cmd("input-send-event", events=[{"type":"abs","data":{"axis":"x","value":20000}}])
cmd("input-send-event", events=[{"type":"btn","data":{"down":False,"button":"left"}}])
cmd("screendump", filename=ppm)
PY
sleep 0.5
kill $QPID 2>/dev/null; wait $QPID 2>/dev/null
echo "--- seriale ---"; cat "$LOG"
fail=0
for pat in "HaikuOS 0.1 - kernel ARM64" "ramfb: schermo attivo" "virtio-input: tablet trovato"; do
  if grep -qE "$pat" "$LOG"; then echo "OK    $pat"; else echo "FALLITO $pat"; fail=1; fi
done
# Punto del tocco: coordinate dal log, pixel bianco sullo schermo; sfondo in un angolo.
python3 - "$PPM" "$LOG" <<'PY'
import re, sys
d = open(sys.argv[1], 'rb').read(); parts = d.split(b'\n', 3)
w, h = map(int, parts[1].split()); px = parts[3]
def at(x, y):
    o = (y * w + x) * 3; return tuple(px[o:o+3])
log = open(sys.argv[2], errors='replace').read()
m = re.search(r'\[touch\] down 0 (\d+) (\d+)', log)
fail = 0
dim_ok = (w, h) == (1280, 800)
print(("OK    " if dim_ok else "FALLITO ") + f"schermo {w}x{h}")
fail |= not dim_ok
if m:
    x, y = int(m.group(1)), int(m.group(2))
    got = at(x, y); ok = got == (255, 255, 255)
    print(("OK    " if ok else "FALLITO ") + f"tocco ({x},{y}) = {got}")
    fail |= not ok
else:
    print("FALLITO tocco non nel log"); fail = 1
got = at(100, 100); ok = got == (32, 32, 32)
print(("OK    " if ok else "FALLITO ") + f"sfondo (100,100) = {got}")
fail |= not ok
sys.exit(1 if fail else 0)
PY
fail=$((fail|$?))
rm -f "$SOCK" "$PPM"
exit $fail
