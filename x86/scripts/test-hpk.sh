#!/usr/bin/env bash
# App installate nel kernel vero (docs/package-format.md): un kernel con `hpk-test` porta due pacchetti di
# prova in Download. Solo tastiera: Cerca «agenda» → Installa → riavvio (l'app c'è ancora) → dal
# Terminale nel Cestino, e si installa «ciao.exe» → riavvio (l'app non c'è più, il Cestino sì, il programma
# Windows è un'app, e «finestra.exe» si installa e si apre: `build/hpk-3.ppm` mostra il Terminale e la finestra).
# Uso: KERNEL_FEATURES=hpk-test bash scripts/build.sh && bash scripts/test-hpk.sh
set -uo pipefail
cd "$(dirname "$0")/.."
disk=build/hpk.img; rm -f "$disk"; truncate -s 64M "$disk"
giro() { # nome, tasti (vedi sotto)
  local n=$1; shift
  rm -f build/hpk-$n.sock build/hpk-$n.log
  timeout 240 qemu-system-x86_64 -snapshot -drive file=build/haikuos.img,format=raw,if=ide,index=0,media=disk \
    -drive file="$disk",format=raw,if=ide,index=1,media=disk,snapshot=off -m 512M -display none -no-reboot \
    -serial file:build/hpk-$n.log -qmp unix:build/hpk-$n.sock,server,nowait -vga none \
    -device virtio-gpu-pci,id=vgpu,xres=1280,yres=800 >/dev/null 2>&1 &
  local pid=$!
  for _ in $(seq 1 400); do grep -qF -e "[desk] scrivania pronta" -e "[PANIC]" build/hpk-$n.log 2>/dev/null && break; sleep 0.5; done
  python3 - "$n" "$@" <<'P'
import json, socket, sys, time
n, passi = sys.argv[1], sys.argv[2:]
s = socket.socket(socket.AF_UNIX); s.connect(f"build/hpk-{n}.sock"); f = s.makefile("rw"); f.readline()
def cmd(c, a=None):
    f.write(json.dumps({"execute": c, **({"arguments": a} if a else {})}) + "\n"); f.flush()
    while "return" not in (r := json.loads(f.readline())) and "error" not in r: pass
def tasti(*k): cmd("send-key", {"keys": [{"type": "qcode", "data": x} for x in k], "hold-time": 40}); time.sleep(0.12)
IT = {" ": "spc", ".": "dot", "/": "shift 7"} # tastiera italiana
cmd("qmp_capabilities"); tasti("ret"); time.sleep(4)
for p in passi: # «t:testo», «k:tasto tasto» o secondi da aspettare
    if p[:2] == "t:": [tasti(*IT.get(c, f"shift {c.lower()}" if c.isupper() else c).split()) for c in p[2:]]
    elif p[:2] == "k:": tasti(*p[2:].split())
    else: time.sleep(float(p))
cmd("screendump", {"filename": f"build/hpk-{n}.ppm", "device": "vgpu"})
P
  kill $pid 2>/dev/null; wait $pid 2>/dev/null
}
ok=1
vuole() { if grep -qF -- "$2" build/hpk-$1.log; then echo "[ok] $3"; else echo "[NO] $3"; ok=0; fi; }
giro 1 k:meta_l "t:agenda.hpk" 1 k:ret 3 k:ret 4
giro 2 k:meta_l t:terminale k:ret 3 "t:rm /Applications/Agenda.hpk" k:ret 3 k:meta_l t:ciao.exe 1 k:ret 3 k:ret 4
giro 3 k:meta_l t:terminale k:ret 3 t:ciao k:ret 3 k:meta_l t:finestra.exe 1 k:ret 3 k:ret 4 k:ret 4 t:ciao 2
vuole 1 "[hpk] app installate: 0" "disco nuovo: nessuna app"
vuole 2 "[hpk] app installate: 1" "installata dall'installer, c'è dopo il riavvio"
vuole 3 "[hpk] app installate: 1, nel Cestino: 1" "nel Cestino: disinstallata, si può ripristinare; ciao.exe installato in un file solo"
# Il giallo delle figure e il blu del titolo che il programma disegna.
python3 - <<'P' && echo "[ok] un programma Windows con la sua finestra" || { echo "[NO] un programma Windows con la sua finestra"; ok=0; }
b = open("build/hpk-3.ppm", "rb").read()[-1280 * 800 * 3:]
px = [b[i:i + 3] for i in range(0, len(b), 3)]
raise SystemExit(not (px.count(bytes([250, 210, 80])) > 5000 and px.count(bytes([20, 60, 160])) > 300))
P
grep -hE "PANIC|ECCEZIONE" build/hpk-[123].log && ok=0
rm -f "$disk" build/hpk-*.sock
[ $ok = 1 ]
