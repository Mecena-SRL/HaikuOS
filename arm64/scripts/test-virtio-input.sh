#!/usr/bin/env bash
# Avvio su QEMU virt con tablet virtio-input. Il tocco arriva da QMP (input-send-event).
set -uo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"
cargo build --release || exit 1
LOG=build-tablet.log
SOCK=$(mktemp -u /tmp/qmp-XXXX.sock)
rm -f "$LOG"
qemu-system-aarch64 -M virt -cpu cortex-a72 -m 128M -nographic \
  -kernel target/aarch64-unknown-none/release/haiku-arm64 \
  -global virtio-mmio.force-legacy=false \
  -device virtio-tablet-device,bus=virtio-mmio-bus.0 \
  -qmp "unix:$SOCK,server=on,wait=off" > "$LOG" 2>&1 &
QPID=$!
python3 - "$SOCK" <<'PY'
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
PY
sleep 1
kill $QPID 2>/dev/null; wait $QPID 2>/dev/null
rm -f "$SOCK"
echo "--- seriale ---"; cat "$LOG"
fail=0
for pat in "HaikuOS 0.1 - kernel ARM64" "timer con interrupt: 3 tick" "virtio-input: tablet trovato" "\[touch\] down 0 312 117" "\[touch\] move 0 390 117" "\[touch\] up 0"; do
  if grep -qE "$pat" "$LOG"; then echo "OK    $pat"; else echo "FALLITO $pat"; fail=1; fi
done
exit $fail
