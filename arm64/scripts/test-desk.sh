#!/usr/bin/env bash
# Scrivania su QEMU virt ARM64 (feature `desk`, schermo 1280x800): parte, disegna, risponde a un tocco.
# MAI ESEGUITO dove è stato scritto (niente QEMU ARM64): se non passa, il difetto è qui o nel kernel.
set -uo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"
cargo build --release --features desk,tablet || exit 1
LOG=build-desk.log
PPM=$(mktemp -u /tmp/desk-XXXX.ppm)
PPM2=$(mktemp -u /tmp/desk2-XXXX.ppm)
SOCK=$(mktemp -u /tmp/qmp-XXXX.sock)
rm -f "$LOG"
qemu-system-aarch64 -M virt -cpu cortex-a72 -m 256M -smp 4 -display none -vnc unix:$SOCK.vnc \
  -serial "file:$LOG" \
  -kernel target/aarch64-unknown-none/release/haiku-arm64 \
  -global virtio-mmio.force-legacy=false \
  -device ramfb \
  -device virtio-tablet-device,id=tab0,bus=virtio-mmio-bus.0 \
  -qmp "unix:$SOCK,server=on,wait=off" > /tmp/qemu-desk.err 2>&1 &
QPID=$!
python3 - "$SOCK" "$PPM" "$PPM2" "$LOG" <<'PY'
import json, socket, sys, time
sock, ppm, ppm2, log = sys.argv[1:5]
s = socket.socket(socket.AF_UNIX)
for _ in range(100):
    try: s.connect(sock); break
    except OSError: time.sleep(0.02)
f = s.makefile('rw')
f.readline()
def cmd(execute, **args):
    f.write(json.dumps({"execute": execute, "arguments": args}) + "\n"); f.flush()
    while True:
        r = json.loads(f.readline())
        if "return" in r or "error" in r: break
    if "error" in r: print("QMP", execute, r["error"], file=sys.stderr)
    time.sleep(0.5)
cmd("qmp_capabilities")
for _ in range(2400):
    try:
        if "scrivania ARM64: avvio" in open(log, errors="replace").read(): break
    except FileNotFoundError: pass
    time.sleep(0.05)
time.sleep(3)
cmd("screendump", filename=ppm)
# Un tocco in basso a sinistra (dove sta l'Indice) e poi un'altra foto.
cmd("input-send-event", events=[{"type":"abs","data":{"axis":"x","value":1500}},{"type":"abs","data":{"axis":"y","value":31000}},{"type":"btn","data":{"down":True,"button":"left"}}])
cmd("input-send-event", events=[{"type":"btn","data":{"down":False,"button":"left"}}])
for _ in range(1200):
    if "[touch] up" in open(log, errors="replace").read(): break
    time.sleep(0.05)
time.sleep(8)
cmd("screendump", filename=ppm2)
PY
sleep 0.5
kill $QPID 2>/dev/null; wait $QPID 2>/dev/null
echo "--- seriale ---"; cat "$LOG"
fail=0
grep -q "scrivania ARM64: avvio" "$LOG" && echo "OK    avvio" || { echo "FALLITO avvio"; fail=1; }
python3 - "$PPM" "$PPM2" <<'PY'
import sys
def load(p):
    d = open(p, 'rb').read(); parts = d.split(b'\n', 3)
    w, h = map(int, parts[1].split()); return w, h, parts[3]
w, h, a = load(sys.argv[1]); _, _, b = load(sys.argv[2])
colors = len({a[i:i+3] for i in range(0, len(a), 3 * 37)})
print(("OK    " if colors > 50 else "FALLITO ") + f"schermo {w}x{h}, {colors} colori (la scrivania è disegnata)")
print(("OK    il tocco cambia lo schermo" if a != b else "NON VERIFICATO: il tocco non ha cambiato lo schermo"))
sys.exit(0 if colors > 50 and a != b else 1)
PY
fail=$((fail|$?))
if [ -n "${KEEP:-}" ]; then cp "$PPM" "$KEEP-1.ppm"; cp "$PPM2" "$KEEP-2.ppm"; fi
rm -f "$SOCK" "$SOCK.vnc" "$PPM" "$PPM2"
exit $fail
