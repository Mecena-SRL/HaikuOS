#!/usr/bin/env bash
# Gestionale: quel che si scrive, si copia e si allega resta dopo lo spegnimento (docs/gestionale.md).
# Primo avvio: riga nuova in Negozio.hbase, il prezzo copiato e incollato, un allegato (build/gestionale-1.png).
# Secondo avvio: si riapre (build/gestionale-2.png).
set -uo pipefail
cd "$(dirname "$0")/.."
disk=build/gestionale.img
rm -f $disk && truncate -s 64M $disk
boot() { # $1 = passo
  rm -f build/gestionale-qmp.sock build/gestionale-$1.log
  timeout 300 qemu-system-x86_64 -snapshot -drive file=build/haikuos.img,format=raw,if=ide,index=0,media=disk \
    -drive file=$disk,format=raw,if=ide,index=1,media=disk,snapshot=off -m 512M -display none -no-reboot \
    -serial file:build/gestionale-$1.log -qmp unix:build/gestionale-qmp.sock,server,nowait -vga none \
    -device virtio-gpu-pci,id=vgpu,xres=1280,yres=800 -rtc base=2026-12-14T12:00:00 >/dev/null 2>&1 &
  local pid=$!
  for _ in $(seq 1 600); do grep -qF -e "[desk] scrivania pronta" -e "[PANIC]" build/gestionale-$1.log 2>/dev/null && break; sleep 0.5; done
  python3 - "$1" <<'P'
import json, socket, sys, time
n = sys.argv[1]
s = socket.socket(socket.AF_UNIX); s.connect("build/gestionale-qmp.sock"); f = s.makefile("rw"); f.readline()
def cmd(c, a=None):
    f.write(json.dumps({"execute": c, **({"arguments": a} if a else {})}) + "\n"); f.flush()
    while "return" not in (r := json.loads(f.readline())) and "error" not in r: pass
def keys(*k): cmd("send-key", {"keys": [{"type": "qcode", "data": x} for x in k]}); time.sleep(0.3)
def write(t):
    for c in t: keys("spc" if c == " " else c)
def shot(name): cmd("screendump", {"filename": f"build/{name}.ppm", "device": "vgpu"})
cmd("qmp_capabilities")
keys("ret"); time.sleep(4)
keys("meta_l"); write("gestionale"); keys("ret"); time.sleep(4)
if n == "1":
    keys("ctrl", "n"); write("riavvio")          # Nome
    for _ in range(4): keys("tab")               # Prezzo
    write("42"); keys("ret")
    keys("up"); keys("down"); keys("ctrl", "c")  # copia il prezzo
    keys("up"); keys("ctrl", "v")                # e lo incolla sulla riga sopra
    keys("down")
    for _ in range(5): keys("right")             # Allegati
    keys("ret"); time.sleep(1); write("benvenuto"); keys("ret"); time.sleep(1); keys("ret")
else:
    keys("ctrl", "f"); write("riavvio"); keys("ret"); keys("down")   # la sua scheda
time.sleep(4)
shot(f"gestionale-{n}")
P
  kill $pid 2>/dev/null; wait $pid 2>/dev/null
  python3 -c "import sys; from PIL import Image; Image.open(sys.argv[1]).save(sys.argv[2])" build/gestionale-$1.ppm build/gestionale-$1.png
}
boot 1
boot 2
