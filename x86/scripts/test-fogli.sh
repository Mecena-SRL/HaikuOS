#!/usr/bin/env bash
# Il lavoro si salva da solo e torna dopo lo spegnimento (docs/carta-e-luce.md §5, fase 6).
# Richiede build/haikuos.img. Primo avvio su un disco Kintsugi nuovo: sblocco, Indice («terminale»,
# poi «testo», Invio), si scrive e ci si ferma (salvataggio), Ctrl+S (sigillo, schermata
# build/fogli-1.png), Alt+Spazio › Informazioni (foglietto del glifo, build/fogli-2.png), Alt+Spazio ›
# «Unisci al foglio dietro» (fascicolo col terminale, build/fogli-4.png). Secondo avvio: il foglio
# torna col suo testo, nel fascicolo (build/fogli-3.png).
set -uo pipefail
cd "$(dirname "$0")/.."
disk=build/fogli.img
rm -f $disk && truncate -s 64M $disk
fail=0
boot() { # $1 = log, $2 = passi
  rm -f "$1" build/fogli-qmp.sock
  timeout 600 qemu-system-x86_64 -snapshot -drive file=build/haikuos.img,format=raw,if=ide,index=0,media=disk \
    -drive file=$disk,format=raw,if=ide,index=1,media=disk,snapshot=off -m 512M -display none -no-reboot \
    -serial file:"$1" -qmp unix:build/fogli-qmp.sock,server,nowait -vga none \
    -device virtio-gpu-pci,id=vgpu,xres=1280,yres=800 -rtc base=2026-12-14T12:00:00 >/dev/null 2>&1 &
  local pid=$!
  for _ in $(seq 1 600); do grep -qF -e "[desk] scrivania pronta" -e "[PANIC]" "$1" 2>/dev/null && break; sleep 0.5; done
  python3 - "$1" "$2" <<'P'
import json, socket, sys, time
log, steps = sys.argv[1], sys.argv[2]
s = socket.socket(socket.AF_UNIX); s.connect("build/fogli-qmp.sock"); f = s.makefile("rw"); f.readline()
def cmd(c, a=None):
    f.write(json.dumps({"execute": c, **({"arguments": a} if a else {})}) + "\n"); f.flush()
    while "return" not in (r := json.loads(f.readline())) and "error" not in r: pass
def keys(*k): cmd("send-key", {"keys": [{"type": "qcode", "data": x} for x in k]}); time.sleep(0.4)
def shot(n): cmd("screendump", {"filename": f"build/fogli-{n}.ppm", "device": "vgpu"})
def until(t, secs, n=1):
    end = time.time() + secs
    while open(log, errors="ignore").read().count(t) < n and time.time() < end:
        cmd("input-send-event", {"events": [{"type": "rel", "data": {"axis": "x", "value": 3}}]}); time.sleep(0.3)
cmd("qmp_capabilities")
keys("ret"); time.sleep(3)
if steps == "1":
    for app in ("terminale", "testo"):
        keys("meta_l")
        for c in app: keys(c)
        keys("ret"); time.sleep(3)
    for c in "ciao dal kernel": keys("spc" if c == " " else c)
    time.sleep(3)
    keys("ctrl", "s"); time.sleep(1); shot(1)
    keys("alt", "spc"); keys("up"); keys("up"); keys("up"); keys("ret"); time.sleep(1); shot(2)
    keys("esc"); time.sleep(1)
    n = open(log, errors="ignore").read().count("[tavoli] salvati")
    # Il puntatore va via dal menu: la scelta con le frecce parte dalla prima voce.
    cmd("input-send-event", {"events": [{"type": "rel", "data": {"axis": "x", "value": 400}}]}); time.sleep(0.5)
    keys("alt", "spc")
    for _ in range(6): keys("down")
    keys("ret"); time.sleep(1); shot(4)
    until("[tavoli] salvati", 30, n + 1)
else:
    until("[tavoli] ritrovati", 30); time.sleep(3); shot(3)
P
  kill $pid 2>/dev/null; wait $pid 2>/dev/null
}
check() { if grep -qF "$2" "$1"; then echo "OK    $2"; else echo "FALLITO $2"; fail=1; fi; }
boot build/fogli-1.log 1
check build/fogli-1.log "[tavoli] salvati"
boot build/fogli-2.log 2
check build/fogli-2.log "[tavoli] ritrovati"
for n in 1 2 3 4; do python3 -c "import sys; from PIL import Image; Image.open(sys.argv[1]).save(sys.argv[2])" build/fogli-$n.ppm build/fogli-$n.png 2>/dev/null; done
exit $fail
