#!/usr/bin/env bash
# Anteprima isolata: dal Cartolina.jpg della scrivania (permesso, immagine build/anteprima-1.png), zoom (2), rotazione (3), prossima (4).
set -uo pipefail
cd "$(dirname "$0")/.."
rm -f build/anteprima-qmp.sock build/anteprima.log
timeout 300 qemu-system-x86_64 -snapshot -drive file=build/haikuos.img,format=raw,if=ide,index=0,media=disk \
  -m 512M -display none -no-reboot -serial file:build/anteprima.log -qmp unix:build/anteprima-qmp.sock,server,nowait -vga none \
  -device virtio-gpu-pci,id=vgpu,xres=1280,yres=800 -rtc base=2026-12-14T12:00:00 >/dev/null 2>&1 &
pid=$!
for _ in $(seq 1 600); do grep -qF -e "[desk] scrivania pronta" -e "[PANIC]" build/anteprima.log 2>/dev/null && break; sleep 0.5; done
python3 - <<'P'
import json, socket, time
s = socket.socket(socket.AF_UNIX); s.connect("build/anteprima-qmp.sock"); f = s.makefile("rw"); f.readline()
def cmd(c, a=None):
    f.write(json.dumps({"execute": c, **({"arguments": a} if a else {})}) + "\n"); f.flush()
    while "return" not in (r := json.loads(f.readline())) and "error" not in r: pass
def keys(*k): cmd("send-key", {"keys": [{"type": "qcode", "data": x} for x in k]}); time.sleep(0.3)
def shot(n): cmd("screendump", {"filename": f"build/anteprima-{n}.ppm", "device": "vgpu"})
cmd("qmp_capabilities")
keys("ret"); time.sleep(4)
def move(dx, dy):
    while dx or dy:
        sx, sy = max(-20, min(20, dx)), max(-20, min(20, dy))
        cmd("input-send-event", {"events": [{"type": "rel", "data": {"axis": "x", "value": sx}}, {"type": "rel", "data": {"axis": "y", "value": sy}}]})
        dx, dy = dx - sx, dy - sy
        time.sleep(0.03)
def click():
    for down in (True, False):
        cmd("input-send-event", {"events": [{"type": "btn", "data": {"button": "left", "down": down}}]}); time.sleep(0.1)
move(-640, -405); move(57, 160)   # angolo in alto a sinistra apre i Tavoli: si parte da fuori
click(); time.sleep(0.3); click(); time.sleep(1); keys("ret"); time.sleep(4); move(808-57,629-160); click(); time.sleep(3); shot(0)
keys("ctrl", "equal"); time.sleep(1); shot(1)
keys("ctrl", "0"); keys("ctrl", "r"); time.sleep(1); shot(2)
keys("right"); time.sleep(2); shot(3)
P
kill $pid 2>/dev/null; wait $pid 2>/dev/null
for n in 0 1 2 3; do python3 -c "import sys; from PIL import Image; Image.open(sys.argv[1]).save(sys.argv[2])" build/anteprima-$n.ppm build/anteprima-$n.png; done
grep -E "PANIC|app fermata" build/anteprima.log
