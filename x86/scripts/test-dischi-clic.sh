#!/usr/bin/env bash
# Clic sulla riga «Dischi e partizioni» del pannello Dischi e archivio: deve aprire l'app Dischi.
# Richiede build/haikuos.img. Schermate: build/clic-1.ppm (prima), build/clic-2.ppm (dopo il clic).
set -uo pipefail
cd "$(dirname "$0")/.."
disk=build/clic.img
rm -f $disk && truncate -s 64M $disk
log=build/clic.log; sock=build/clic-qmp.sock
rm -f "$log" "$sock"
timeout 600 qemu-system-x86_64 -snapshot -drive file=build/haikuos.img,format=raw,if=ide,index=0,media=disk \
  -drive file=$disk,format=raw,if=ide,index=1,media=disk,snapshot=off -m 512M -display none -no-reboot \
  -serial file:"$log" -qmp unix:$sock,server,nowait -vga none \
  -device virtio-gpu-pci,id=vgpu,xres=1280,yres=800 >/dev/null 2>&1 &
pid=$!
for _ in $(seq 1 600); do grep -qF -e "[desk] scrivania pronta" -e "[PANIC]" "$log" 2>/dev/null && break; sleep 0.5; done
python3 - "$sock" "${DX:-0}" "${DY:-0}" <<'P'
import json, socket, sys, time
sock, dx, dy = sys.argv[1], int(sys.argv[2]), int(sys.argv[3])
s = socket.socket(socket.AF_UNIX); s.connect(sock); f = s.makefile("rw"); f.readline()
def cmd(c, a=None):
    f.write(json.dumps({"execute": c, **({"arguments": a} if a else {})}) + "\n"); f.flush()
    while "return" not in (r := json.loads(f.readline())) and "error" not in r: pass
def keys(*k): cmd("send-key", {"keys": [{"type": "qcode", "data": x} for x in k]}); time.sleep(0.5)
def rel(x, y):
    while x or y:
        sx = max(-20, min(20, x)); sy = max(-20, min(20, y))
        ev = []
        if sx: ev.append({"type": "rel", "data": {"axis": "x", "value": sx}})
        if sy: ev.append({"type": "rel", "data": {"axis": "y", "value": sy}})
        cmd("input-send-event", {"events": ev}); time.sleep(0.08); x -= sx; y -= sy
    time.sleep(0.5)
def click():
    cmd("input-send-event", {"events": [{"type": "btn", "data": {"button": "left", "down": True}}]}); time.sleep(0.3)
    cmd("input-send-event", {"events": [{"type": "btn", "data": {"button": "left", "down": False}}]}); time.sleep(0.5)
def shot(n): cmd("screendump", {"filename": n, "device": "vgpu"}); time.sleep(0.5)
cmd("qmp_capabilities")
keys("ret"); time.sleep(3)
keys("meta_l")
for c in "impostazioni": keys(c)
keys("ret"); time.sleep(3)
keys("esc"); time.sleep(1)
for c in "dischi": keys(c)
keys("ret"); time.sleep(3)
shot("build/clic-1.ppm")
rel(dx, dy); time.sleep(0.5)
click(); time.sleep(2); click(); time.sleep(3)
shot("build/clic-2.ppm")
P
kill $pid 2>/dev/null; wait $pid 2>/dev/null
python3 -c "from PIL import Image; [Image.open(f'build/clic-{n}.ppm').save(f'build/clic-{n}.png') for n in (1,2)]" 2>/dev/null
echo done
