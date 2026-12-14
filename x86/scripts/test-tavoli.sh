#!/usr/bin/env bash
# Tavoli ritrovati dopo lo spegnimento (docs/carta-e-luce.md §5, fase 3). Richiede build/haikuos.img.
# Primo avvio su un disco Kintsugi nuovo: sblocco, Super+Tab, F2 «tesi», un foglio dall'Indice
# (Super, «leggimi», Invio). Secondo avvio: il tavolo e il foglio tornano (schermata build/tavoli-2.png).
set -uo pipefail
cd "$(dirname "$0")/.."
disk=build/tavoli.img
rm -f $disk && truncate -s 64M $disk
fail=0
boot() { # $1 = log, $2 = passi
  rm -f "$1" build/tavoli-qmp.sock
  timeout 600 qemu-system-x86_64 -snapshot -drive file=build/haikuos.img,format=raw,if=ide,index=0,media=disk \
    -drive file=$disk,format=raw,if=ide,index=1,media=disk,snapshot=off -m 512M -display none -no-reboot \
    -serial file:"$1" -qmp unix:build/tavoli-qmp.sock,server,nowait -vga none \
    -device virtio-gpu-pci,id=vgpu,xres=1280,yres=800 >/dev/null 2>&1 &
  local pid=$!
  for _ in $(seq 1 600); do grep -qF -e "[desk] scrivania pronta" -e "[PANIC]" "$1" 2>/dev/null && break; sleep 0.5; done
  python3 - "$1" "$2" <<'P'
import json, socket, sys, time
log, steps = sys.argv[1], sys.argv[2]
s = socket.socket(socket.AF_UNIX); s.connect("build/tavoli-qmp.sock"); f = s.makefile("rw"); f.readline()
def cmd(c, a=None):
    f.write(json.dumps({"execute": c, **({"arguments": a} if a else {})}) + "\n"); f.flush()
    while "return" not in (r := json.loads(f.readline())) and "error" not in r: pass
def keys(*k): cmd("send-key", {"keys": [{"type": "qcode", "data": x} for x in k]}); time.sleep(0.4)
def until(t, secs, n=1):
    end = time.time() + secs
    while open(log, errors="ignore").read().count(t) < n and time.time() < end:
        cmd("input-send-event", {"events": [{"type": "rel", "data": {"axis": "x", "value": 3}}]}); time.sleep(0.3)
cmd("qmp_capabilities")
keys("ret"); time.sleep(3)
if steps == "1":
    keys("meta_l", "tab"); keys("f2")
    for c in "tesi": keys(c)
    keys("ret"); keys("esc"); until("[tavoli] salvati", 30)
    keys("meta_l")
    for c in "leggimi": keys(c)
    keys("ret"); until("[tavoli] salvati", 30, 2)
else:
    until("[tavoli] ritrovati", 30); time.sleep(2)
    cmd("screendump", {"filename": "build/tavoli-2.ppm", "device": "vgpu"})
P
  kill $pid 2>/dev/null; wait $pid 2>/dev/null
}
check() { if grep -qF "$2" "$1"; then echo "OK    $2"; else echo "FALLITO $2"; fail=1; fi; }
boot build/tavoli-1.log 1
check build/tavoli-1.log "[tavoli] nuovi"
check build/tavoli-1.log "[tavoli] salvati"
boot build/tavoli-2.log 2
check build/tavoli-2.log "[tavoli] ritrovati"
python3 -c "from PIL import Image; Image.open('build/tavoli-2.ppm').save('build/tavoli-2.png')" 2>/dev/null
exit $fail
