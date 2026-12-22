#!/usr/bin/env bash
# Molte app isolate insieme (prima il tetto era 4): ne apre 8 da Spotlight, build/molte-0.png = l'ultima.
set -uo pipefail
cd "$(dirname "$0")/.."
rm -f build/molte-qmp.sock build/molte.log
timeout 300 qemu-system-x86_64 -snapshot -drive file=build/haikuos.img,format=raw,if=ide,index=0,media=disk \
  -m 512M -display none -no-reboot -serial file:build/molte.log -qmp unix:build/molte-qmp.sock,server,nowait -vga none \
  -device virtio-gpu-pci,id=vgpu,xres=1280,yres=800 -rtc base=2026-12-14T12:00:00 >/dev/null 2>&1 &
pid=$!
for _ in $(seq 1 600); do grep -qF -e "[desk] scrivania pronta" -e "[PANIC]" build/molte.log 2>/dev/null && break; sleep 0.5; done
python3 - <<'P'
import json, socket, time
s = socket.socket(socket.AF_UNIX); s.connect("build/molte-qmp.sock"); f = s.makefile("rw"); f.readline()
def cmd(c, a=None):
    f.write(json.dumps({"execute": c, **({"arguments": a} if a else {})}) + "\n"); f.flush()
    while "return" not in (r := json.loads(f.readline())) and "error" not in r: pass
def keys(*k): cmd("send-key", {"keys": [{"type": "qcode", "data": x} for x in k]}); time.sleep(0.3)
cmd("qmp_capabilities")
keys("ret"); time.sleep(4)
for i, nome in enumerate(["calcolatrice", "orologio", "dizionario", "calendario", "musica", "foto", "contatti", "posta"]):
    keys("meta_l"); [keys(c) for c in nome]; keys("ret"); time.sleep(3)
cmd("screendump", {"filename": "build/molte-0.ppm", "device": "vgpu"})
P
kill $pid 2>/dev/null; wait $pid 2>/dev/null
python3 -c "from PIL import Image; Image.open('build/molte-0.ppm').save('build/molte-0.png')"
grep -aE "PANIC|app fermata|non parte|ERRORE" build/molte.log
