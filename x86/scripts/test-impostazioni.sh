#!/usr/bin/env bash
# Primo avvio delle Impostazioni (docs/carta-e-luce.md §5, fase 3). Richiede build/haikuos.img.
# Primo avvio su un disco nuovo: sblocco, Super, «impostazioni», Invio: la pagina del primo avvio
# (build/impostazioni-1.png), quattro Avanti e Fatto. Il segno «fatto» va salvato in /Library/Setup.
# Secondo avvio: la pagina delle categorie, senza primo avvio (build/impostazioni-2.png).
set -uo pipefail
cd "$(dirname "$0")/.."
disk=build/impostazioni.img
rm -f $disk && truncate -s 64M $disk
fail=0
boot() { # $1 = log, $2 = passi (1 primo avvio, 2 secondo avvio)
  rm -f "$1" build/impostazioni-qmp.sock
  timeout 600 qemu-system-x86_64 -snapshot -drive file=build/haikuos.img,format=raw,if=ide,index=0,media=disk \
    -drive file=$disk,format=raw,if=ide,index=1,media=disk,snapshot=off -m 512M -display none -no-reboot \
    -serial file:"$1" -qmp unix:build/impostazioni-qmp.sock,server,nowait -vga none \
    -device virtio-gpu-pci,id=vgpu,xres=1280,yres=800 >/dev/null 2>&1 &
  local pid=$!
  for _ in $(seq 1 600); do grep -qF -e "[desk] scrivania pronta" -e "[PANIC]" "$1" 2>/dev/null && break; sleep 0.5; done
  python3 - "$1" "$2" <<'P'
import json, socket, sys, time
log, steps = sys.argv[1], sys.argv[2]
s = socket.socket(socket.AF_UNIX); s.connect("build/impostazioni-qmp.sock"); f = s.makefile("rw"); f.readline()
def cmd(c, a=None):
    f.write(json.dumps({"execute": c, **({"arguments": a} if a else {})}) + "\n"); f.flush()
    while "return" not in (r := json.loads(f.readline())) and "error" not in r: pass
def keys(*k): cmd("send-key", {"keys": [{"type": "qcode", "data": x} for x in k]}); time.sleep(0.4)
def shot(name): cmd("screendump", {"filename": name, "device": "vgpu"}); time.sleep(0.5)
cmd("qmp_capabilities")
keys("ret"); time.sleep(3)
if steps == "1":
    keys("meta_l")
    for c in "impostazioni": keys(c)
    keys("ret"); time.sleep(3)
    shot("build/impostazioni-1.ppm")
    for _ in range(4): keys("ret"); time.sleep(0.5)
    keys("ret"); time.sleep(3)
    cmd("screendump", {"filename": "build/impostazioni-fine.ppm", "device": "vgpu"})
else:
    time.sleep(3)
    shot("build/impostazioni-2.ppm")
P
  kill $pid 2>/dev/null; wait $pid 2>/dev/null
}
check() { if grep -qF "$2" "$1"; then echo "OK    $2"; else echo "FALLITO $2"; fail=1; fi; }
boot build/impostazioni-1.log 1
check build/impostazioni-1.log "[ok] primo avvio salvato"
boot build/impostazioni-2.log 2
python3 -c "from PIL import Image; [Image.open(f'build/{n}.ppm').save(f'build/{n}.png') for n in ['impostazioni-1','impostazioni-2']]" 2>/dev/null
exit $fail
