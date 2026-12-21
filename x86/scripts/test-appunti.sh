#!/usr/bin/env bash
# Le note nelle sottocartelle di Documenti restano dopo lo spegnimento (docs/appunti.md §8).
# Primo avvio: Appunti dall'Indice, Ctrl+K «monolite» apre Progetti/Note, si scrive « zz» (build/appunti-1.png).
# Secondo avvio: Ctrl+K «zz» la ritrova (build/appunti-2.png).
set -uo pipefail
cd "$(dirname "$0")/.."
disk=build/appunti.img
rm -f $disk && truncate -s 64M $disk
boot() { # $1 = passo
  rm -f build/appunti-qmp.sock build/appunti-$1.log
  timeout 300 qemu-system-x86_64 -snapshot -drive file=build/haikuos.img,format=raw,if=ide,index=0,media=disk \
    -drive file=$disk,format=raw,if=ide,index=1,media=disk,snapshot=off -m 512M -display none -no-reboot \
    -serial file:build/appunti-$1.log -qmp unix:build/appunti-qmp.sock,server,nowait -vga none \
    -device virtio-gpu-pci,id=vgpu,xres=1280,yres=800 -rtc base=2026-12-14T12:00:00 >/dev/null 2>&1 &
  local pid=$!
  for _ in $(seq 1 600); do grep -qF -e "[desk] scrivania pronta" -e "[PANIC]" build/appunti-$1.log 2>/dev/null && break; sleep 0.5; done
  python3 - "$1" <<'P'
import json, socket, sys, time
n = sys.argv[1]
s = socket.socket(socket.AF_UNIX); s.connect("build/appunti-qmp.sock"); f = s.makefile("rw"); f.readline()
def cmd(c, a=None):
    f.write(json.dumps({"execute": c, **({"arguments": a} if a else {})}) + "\n"); f.flush()
    while "return" not in (r := json.loads(f.readline())) and "error" not in r: pass
def keys(*k): cmd("send-key", {"keys": [{"type": "qcode", "data": x} for x in k]}); time.sleep(0.3)
def write(t):
    for c in t: keys("spc" if c == " " else c)
cmd("qmp_capabilities")
keys("ret"); time.sleep(4)
keys("meta_l"); write("appunti"); keys("ret"); time.sleep(3)
keys("ctrl", "k"); write("monolite" if n == "1" else "zz"); time.sleep(1)
if n == "1":
    keys("ret"); time.sleep(1); keys("end"); write(" zz")
time.sleep(4)
cmd("screendump", {"filename": f"build/appunti-{n}.ppm", "device": "vgpu"})
P
  kill $pid 2>/dev/null; wait $pid 2>/dev/null
  python3 -c "import sys; from PIL import Image; Image.open(sys.argv[1]).save(sys.argv[2])" build/appunti-$1.ppm build/appunti-$1.png
}
boot 1
boot 2
