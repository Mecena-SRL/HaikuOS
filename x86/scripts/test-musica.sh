#!/usr/bin/env bash
# Musica isolata: chiede «Musica», poi Album (build/musica-1.png), brani (2), un brano che suona (3), Video (4).
set -uo pipefail
cd "$(dirname "$0")/.."
rm -f build/musica-qmp.sock build/musica.log
timeout 300 qemu-system-x86_64 -snapshot -drive file=build/haikuos.img,format=raw,if=ide,index=0,media=disk \
  -m 512M -display none -no-reboot -serial file:build/musica.log -qmp unix:build/musica-qmp.sock,server,nowait -vga none \
  -device virtio-gpu-pci,id=vgpu,xres=1280,yres=800 -rtc base=2026-12-14T12:00:00 >/dev/null 2>&1 &
pid=$!
for _ in $(seq 1 600); do grep -qF -e "[desk] scrivania pronta" -e "[PANIC]" build/musica.log 2>/dev/null && break; sleep 0.5; done
python3 - <<'P'
import json, socket, time
s = socket.socket(socket.AF_UNIX); s.connect("build/musica-qmp.sock"); f = s.makefile("rw"); f.readline()
def cmd(c, a=None):
    f.write(json.dumps({"execute": c, **({"arguments": a} if a else {})}) + "\n"); f.flush()
    while "return" not in (r := json.loads(f.readline())) and "error" not in r: pass
def keys(*k): cmd("send-key", {"keys": [{"type": "qcode", "data": x} for x in k]}); time.sleep(0.3)
def shot(n): cmd("screendump", {"filename": f"build/musica-{n}.ppm", "device": "vgpu"})
cmd("qmp_capabilities")
keys("ret"); time.sleep(4)
keys("meta_l"); [keys(c) for c in "musica"]; keys("ret"); time.sleep(3)
shot(0); keys("ret"); time.sleep(3); shot(1)
keys("tab"); keys("tab"); time.sleep(2); shot(2)
keys("down"); keys("ret"); time.sleep(4); shot(3)
keys("tab"); keys("ret"); time.sleep(3); shot(4)
P
kill $pid 2>/dev/null; wait $pid 2>/dev/null
for n in 0 1 2 3 4; do python3 -c "import sys; from PIL import Image; Image.open(sys.argv[1]).save(sys.argv[2])" build/musica-$n.ppm build/musica-$n.png; done
grep -E "PANIC|app fermata" build/musica.log
