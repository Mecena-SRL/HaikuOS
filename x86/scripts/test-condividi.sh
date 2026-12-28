#!/usr/bin/env bash
# Diapason consegna una canzone nel kernel, in QEMU: il brano finito, la tavola della consegna, poi «Condividi il
# brano», l'MP3 scritto sul disco a pezzetti (build/condividi-1*.png). Secondo avvio, stesso disco: la canzone è ancora in Musica, con la sua copertina
# (build/condividi-2*.png). Passa se il registro dice tutte e due le cose.
set -uo pipefail
cd "$(dirname "$0")/.."
disk=build/condividi.img
rm -f $disk build/condividi-* && truncate -s 256M $disk
boot() { # $1 = passo
  rm -f build/condividi-qmp.sock build/condividi-$1.log
  timeout 900 qemu-system-x86_64 -snapshot -drive file=build/haikuos.img,format=raw,if=ide,index=0,media=disk \
    -drive file=$disk,format=raw,if=ide,index=1,media=disk,snapshot=off -m 512M -smp 2 -display none -no-reboot \
    -serial file:build/condividi-$1.log -qmp unix:build/condividi-qmp.sock,server,nowait -vga none \
    -device virtio-gpu-pci,id=vgpu,xres=1440,yres=900 -rtc base=2026-12-14T21:00:00 >/dev/null 2>&1 &
  local pid=$!
  for _ in $(seq 1 400); do grep -qF -e "[desk] scrivania pronta" -e "[PANIC]" build/condividi-$1.log 2>/dev/null && break; sleep 0.5; done
  python3 - "$1" <<'P'
import json, socket, sys, time
n = sys.argv[1]
s = socket.socket(socket.AF_UNIX); s.connect("build/condividi-qmp.sock"); f = s.makefile("rw"); f.readline()
def cmd(c, a=None):
    f.write(json.dumps({"execute": c, **({"arguments": a} if a else {})}) + "\n"); f.flush()
    while "return" not in (r := json.loads(f.readline())) and "error" not in r: pass
def keys(*k): cmd("send-key", {"keys": [{"type": "qcode", "data": x} for x in k]}); time.sleep(0.4)
def write(t): [keys("spc" if c == " " else c) for c in t]
def shot(k): cmd("screendump", {"filename": f"build/condividi-{n}{k}.ppm", "device": "vgpu"}); time.sleep(0.5)
def log(t, s):
    for _ in range(s * 2):
        if t in open(f"build/condividi-{n}.log", errors="replace").read(): return
        time.sleep(0.5)
cmd("qmp_capabilities")
keys("ret"); time.sleep(4)
if n == "1":
    keys("meta_l"); write("diapason"); keys("ret"); time.sleep(5)
    [keys("right") for _ in range(5)]; keys("ret"); time.sleep(4)
    keys("meta_l"); write("brano finito"); time.sleep(2); keys("ret"); time.sleep(45); shot("f")
    keys("meta_l"); write("consegna"); time.sleep(2); keys("ret"); time.sleep(4); shot("g")
    keys("meta_l"); write("condividi il"); time.sleep(2); shot("a"); keys("ret"); time.sleep(8); shot("b")
    keys("ret"); time.sleep(10); shot("c")
    log("[musica] scritto", 600); time.sleep(3); shot("d"); time.sleep(8)
else:
    keys("meta_l"); write("musica"); keys("ret"); time.sleep(8); keys("ret"); time.sleep(8); shot("a")
P
  kill $pid 2>/dev/null; wait $pid 2>/dev/null
  for f in build/condividi-$1?.ppm; do python3 -c "import sys; from PIL import Image; Image.open(sys.argv[1]).save(sys.argv[2])" $f ${f%.ppm}.png; done
}
boot 1
boot 2
grep -aE "PANIC|guasto" build/condividi-?.log && exit 1
grep -a "\[musica\]" build/condividi-?.log
grep -qa "\[musica\] scritto" build/condividi-1.log && grep -qa "\[musica\] 1 in casa" build/condividi-2.log
