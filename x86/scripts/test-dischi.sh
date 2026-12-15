#!/usr/bin/env bash
# Pannello «Dischi e archivio» delle Impostazioni (docs/impostazioni.md). Richiede build/haikuos.img.
# Disco nuovo: sblocco, Super, «impostazioni», Invio; Esc salta il primo avvio;
# cerca «dischi» e Invio apre il pannello Dischi e archivio. Schermata: build/dischi.png.
set -uo pipefail
cd "$(dirname "$0")/.."
disk=build/dischi.img
rm -f $disk && truncate -s 64M $disk
log=build/dischi.log
rm -f "$log" build/dischi-qmp.sock
timeout 600 qemu-system-x86_64 -snapshot -drive file=build/haikuos.img,format=raw,if=ide,index=0,media=disk \
  -drive file=$disk,format=raw,if=ide,index=1,media=disk,snapshot=off -m 512M -display none -no-reboot \
  -serial file:"$log" -qmp unix:build/dischi-qmp.sock,server,nowait -vga none \
  -device virtio-gpu-pci,id=vgpu,xres=1280,yres=800 >/dev/null 2>&1 &
pid=$!
for _ in $(seq 1 600); do grep -qF -e "[desk] scrivania pronta" -e "[PANIC]" "$log" 2>/dev/null && break; sleep 0.5; done
python3 - <<'P'
import json, socket, time
s = socket.socket(socket.AF_UNIX); s.connect("build/dischi-qmp.sock"); f = s.makefile("rw"); f.readline()
def cmd(c, a=None):
    f.write(json.dumps({"execute": c, **({"arguments": a} if a else {})}) + "\n"); f.flush()
    while "return" not in (r := json.loads(f.readline())) and "error" not in r: pass
def keys(*k): cmd("send-key", {"keys": [{"type": "qcode", "data": x} for x in k]}); time.sleep(0.5)
cmd("qmp_capabilities")
keys("ret"); time.sleep(3)
keys("meta_l")
for c in "impostazioni": keys(c)
keys("ret"); time.sleep(3)
keys("esc"); time.sleep(1)
for c in "dischi": keys(c)
time.sleep(1)
keys("ret"); time.sleep(3)
cmd("screendump", {"filename": "build/dischi.ppm", "device": "vgpu"}); time.sleep(0.5)
P
kill $pid 2>/dev/null; wait $pid 2>/dev/null
python3 -c "from PIL import Image; Image.open('build/dischi.ppm').save('build/dischi.png')" 2>/dev/null
echo done
