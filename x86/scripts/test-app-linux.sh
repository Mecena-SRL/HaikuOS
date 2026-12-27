#!/usr/bin/env bash
# App Linux nel kernel vero (docs/compat-layer.md): `apt install NOME` dal Terminale, coi pacchetti veri di Ubuntu,
# poi la sua finestra dopo un riavvio. Serve la rete (web-bridge.py fa da ponte).
# Uso: test-app-linux.sh [NOME|github.com/chi/cosa|nome.di.Flathub] [attesa_s] → build/app-NOME-{1,2,3}.png
# Un installer `.sh`: `PRIMA="echo '…' > ciao.sh" test-app-linux.sh ./ciao.sh` (PRIMA = una riga da scrivere prima).
# Un'app con le finestre: `POI="40 t:12+3 k:ret 2"` è quello che si fa quando è aperta, prima della terza foto.
# Un comando che scrive nella casa dell'app, e quello che la rilegge dopo il riavvio: `SCRIVI='busybox sh -c …' RILEGGI='…'
# SECONDI=120 test-app-linux.sh busybox-static`.
# I link vanno al GitHub finto (github-finto.py): `GITHUB_FINTO=porta`. Se il progetto si compila: `RAM=3072 ATTESA=secondi`.
set -uo pipefail
cd "$(dirname "$0")/.."
cosa=${1:-htop}; n=${cosa##*/}; n=${n%.sh}; w=${2:-60}; w2=${ATTESA:-20}
. scripts/certs.sh
[ -f build/web.img ] || { KERNEL_FEATURES=web-test ./scripts/build.sh >/dev/null 2>&1 || { echo "FALLITO build"; exit 1; }; cp build/haikuos.img build/web.img; }
python3 scripts/web-bridge.py $T/srv.pem $T/srv.key > build/app-$n-ponte.log 2>&1 &
br=$!
disk=build/app-$n.img; rm -f "$disk"; truncate -s ${DISCO:-256M} "$disk"
giro() { # numero, tasti (`t:testo`, `k:tasto+tasto`, `f:foto`, `a:riga da aspettare sulla seriale`, secondi)
  local g=$1 log=build/app-$n-$1.log sock=build/app-$n.sock; shift
  rm -f "$sock" "$log"
  timeout $((400 + w + w2 + ${SECONDI:-120})) qemu-system-x86_64 -snapshot -drive file=build/web.img,format=raw,if=ide,index=0,media=disk \
    -drive file="$disk",format=raw,if=ide,index=1,media=disk,snapshot=off -m ${RAM:-1024}M -display none -no-reboot \
    -serial file:"$log" -qmp unix:"$sock",server,nowait -vga none -device virtio-gpu-pci,id=vgpu,xres=1280,yres=800 \
    -rtc base=utc -netdev user,id=n0 -device virtio-net-pci,netdev=n0 >/dev/null 2>&1 &
  local pid=$!
  for _ in $(seq 1 600); do grep -qF -e "[desk] scrivania pronta" -e "[PANIC]" "$log" 2>/dev/null && break; sleep 0.5; done
  python3 - "$sock" "$log" "$n" "$@" <<'P'
import json, socket, sys, time
sock, log, n, passi = sys.argv[1], sys.argv[2], sys.argv[3], sys.argv[4:]
s = socket.socket(socket.AF_UNIX); s.connect(sock); f = s.makefile("rw"); f.readline()
def cmd(c, a=None):
    f.write(json.dumps({"execute": c, **({"arguments": a} if a else {})}) + "\n"); f.flush()
    while "return" not in (r := json.loads(f.readline())) and "error" not in r: pass
def tasti(*k): cmd("send-key", {"keys": [{"type": "qcode", "data": x} for x in k], "hold-time": 40}); time.sleep(0.12)
IT = {" ": "spc", ":": "shift dot", "-": "slash", ".": "dot", "/": "shift 7", ";": "shift comma", "_": "shift slash", "'": "minus", ">": "shift less", "$": "shift 4", "(": "shift 8", ")": "shift 9", "+": "bracket_right", "&": "shift 6", "=": "shift 0"} # tastiera italiana
cmd("qmp_capabilities"); tasti("ret"); time.sleep(4)
for p in passi:
    if p[:2] == "t:": [tasti(*IT.get(c, f"shift {c.lower()}" if c.isupper() else c).split()) for c in p[2:]]
    elif p[:2] == "k:": tasti(*p[2:].replace("+", " ").split())
    elif p[:2] == "f:": cmd("screendump", {"filename": f"build/app-{n}-{p[2:]}.ppm", "device": "vgpu"})
    elif p[:2] == "a:":
        t = time.time()
        while time.time() - t < 300 and p[2:] not in open(log, errors="replace").read(): time.sleep(0.5)
        print(f"{p[2:]}: {time.time() - t:.0f} s")
    else: time.sleep(float(p))
P
  kill $pid 2>/dev/null; wait $pid 2>/dev/null
}
giro 1 k:meta_l t:terminale k:ret 3 ${PRIMA:+"t:$PRIMA" k:ret 2} "t:apt install $cosa" k:ret "$w" f:1 t:s "$w2" f:2 ${SCRIVI:+"t:$SCRIVI" k:ret "${SECONDI:-120}" f:2}
if [ -n "${RILEGGI:-}" ]; then giro 2 k:meta_l t:terminale k:ret 3 "t:$RILEGGI" k:ret "${SECONDI:-120}" f:3; else
giro 2 k:meta_l "t:${n##*.}" 1 k:ret ${POI:-6} f:3; fi
kill $br 2>/dev/null
for i in 1 2 3; do [ -f build/app-$n-$i.ppm ] && python3 -c "import sys; from PIL import Image; Image.open(sys.argv[1]).save(sys.argv[2])" build/app-$n-$i.ppm build/app-$n-$i.png; done
rm -f build/app-$n-*.ppm "$disk" build/app-$n.sock
grep -haE "PANIC|ECCEZIONE|\[hpk\]" build/app-$n-[12].log; cat build/app-$n-ponte.log | sort | uniq -c
