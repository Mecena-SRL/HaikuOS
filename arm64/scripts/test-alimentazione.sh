#!/usr/bin/env bash
# Alimentazione su QEMU virt: schermo spento e sospensione dopo inattività, sveglia col tocco.
# Build con `prova-alim` (1 s schermo spento, 3 s sospensione). Schermo letto con screendump QMP.
set -uo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"
cargo build --release --features prova-alim || exit 1
LOG=build-alim.log
PPM=$(mktemp -u /tmp/alim-XXXX.ppm)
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
def send(ev):
    cmd("input-send-event", events=ev)
def shot(name):
    cmd("screendump", filename=f"{ppm}.{name}.ppm")
def logtxt():
    try: return open(log, errors="replace").read()
    except FileNotFoundError: return ""
def wait_for(text, limit=10.0):
    t0 = time.time()
    while text not in logtxt() and time.time() - t0 < limit: time.sleep(0.05)
    return text in logtxt()
cmd("qmp_capabilities")
ok = wait_for("virtio-input: tablet trovato")
shot("a")                              # appena avviato: sveglio, sfondo
ok &= wait_for("schermo spento")       # dopo 1 s di inattività
time.sleep(0.2); shot("b")             # schermo spento
send([{"type":"abs","data":{"axis":"x","value":16000}},{"type":"abs","data":{"axis":"y","value":8000}},{"type":"btn","data":{"down":True,"button":"left"}}])
send([{"type":"btn","data":{"down":False,"button":"left"}}])
ok &= wait_for("sveglio: tocco")
time.sleep(0.3); shot("c")             # sveglio dal tocco: punto a 312,117
ok &= wait_for("sospeso", 15.0)        # 3 s di inattività dal tocco
print("eventi:", "OK" if ok else "FALLITO")
PY
sleep 0.5
kill $QPID 2>/dev/null; wait $QPID 2>/dev/null
echo "--- seriale ---"; cat "$LOG"
fail=0
for pat in "schermo spento" "sveglio: tocco" "sospeso"; do
  if grep -q "$pat" "$LOG"; then echo "OK    $pat"; else echo "FALLITO $pat"; fail=1; fi
done
# Pixel: a=sfondo, b=spento (nero), c=sfondo con punto bianco.
python3 - "$PPM" <<'PY'
import sys
def load(p):
    d = open(p, 'rb').read(); parts = d.split(b'\n', 3)
    w, h = map(int, parts[1].split()); return w, parts[3]
def at(img, x, y):
    w, px = img; o = (y * w + x) * 3; return tuple(px[o:o+3])
base = sys.argv[1]
checks = [("a", 100, 100, (32,32,32)), ("b", 100, 100, (0,0,0)), ("c", 312, 117, (255,255,255)), ("c", 100, 100, (32,32,32))]
fail = 0
for shot, x, y, want in checks:
    got = at(load(f"{base}.{shot}.ppm"), x, y); ok = got == want; fail |= not ok
    print(("OK    " if ok else "FALLITO ") + f"schermo {shot} ({x},{y}) = {got}")
sys.exit(fail)
PY
fail=$((fail|$?))
rm -f "$SOCK" "$PPM".*.ppm
exit $fail
