#!/usr/bin/env bash
# Un programma Windows vero con le finestre, nel kernel vero in QEMU, con la rete (docs/compat-layer.md §0.2). Non sta nel
# repo: lo dà chi prova. Sta in Download col nome «prova.exe» (o «prova.msi»…); i passi lo installano, lo aprono e lo usano.
# Uso: test-win-app.sh PROGRAMMA.exe PASSI…   → build/win-app-NOME.png. Col kernel di prova già fatto: PRONTO=1.
# RAM=3072: con più memoria. CPU=max,avx2=off,vaes=off per i programmi del Mac (`PROGRAMMA.dmg`, `.pkg`): vogliono SSE4.1,
# e con AVX2 QEMU 8.2 ferma quelli con Qt (docs/compat-layer.md §0.4).
# DISCO=3G LIMITE=900 per quelli enormi (LibreOffice): il disco delle app, e quanti secondi può durare.
# CON=file: un altro file in Download, da aprire con lui. SUONO=file.wav: con una scheda audio, e quello che si sente.
# Passi: `t:testo`, `k:tasto+tasto`, `c:x,y` clic in quel punto dello schermo, `f:NOME` foto, o secondi da aspettare.
# Il computer che prova si vede da dentro all'indirizzo 10.0.2.2.
set -uo pipefail
exe=$(realpath "$1"); shift
con=(); [ -n "${CON:-}" ] && con+=(-fw_cfg "name=opt/prova/scaricati/$(basename "$CON"),file=$(realpath "$CON")")
[ -n "${SUONO:-}" ] && con+=(-audiodev "wav,id=snd,path=$(realpath -m "$SUONO"),timer-period=1000" -device ich9-intel-hda -device hda-output,audiodev=snd)
cd "$(dirname "$0")/.."
. scripts/win-img.sh
log=build/win-app.log; rm -f $log build/win-app*.ppm build/win-app*.png build/win-app-disco.img build/win-app.sock; truncate -s "${DISCO:-512M}" build/win-app-disco.img
timeout "${LIMITE:-400}" qemu-system-x86_64 -snapshot -drive file=build/win.img,format=raw,if=ide,index=0,media=disk \
  -drive file=build/win-app-disco.img,format=raw,if=ide,index=1,media=disk -m "${RAM:-1024}M" -cpu "${CPU:-qemu64}" -display none -no-reboot \
  -fw_cfg "name=opt/prova/scaricati/prova.${exe##*.},file=$exe" -serial file:$log -qmp unix:build/win-app.sock,server,nowait -vga none -device virtio-gpu-pci,id=vgpu,xres=1280,yres=800 \
  ${con[@]+"${con[@]}"} -netdev user,id=n0 -device virtio-net-pci,netdev=n0 >/dev/null 2>&1 &
pid=$!
for _ in $(seq 1 400); do grep -qF -e "[desk] scrivania pronta" -e "[PANIC]" $log 2>/dev/null && break; sleep 0.5; done
python3 - "$@" <<'P'
import json, socket, sys, time
s = socket.socket(socket.AF_UNIX); s.connect("build/win-app.sock"); f = s.makefile("rw"); f.readline()
def cmd(c, a=None):
    f.write(json.dumps({"execute": c, **({"arguments": a} if a else {})}) + "\n"); f.flush()
    while "return" not in (r := json.loads(f.readline())) and "error" not in r: pass
def tasti(*k): cmd("send-key", {"keys": [{"type": "qcode", "data": x} for x in k], "hold-time": 40}); time.sleep(0.12)
def eventi(*e): cmd("input-send-event", {"events": [{"type": t, "data": d} for t, d in e]}); time.sleep(0.05)
def muovi(x, y):
    while x or y:
        a, b = max(-100, min(100, x)), max(-100, min(100, y)); x -= a; y -= b
        eventi(("rel", {"axis": "x", "value": a}), ("rel", {"axis": "y", "value": b}))
IT = {" ": "spc", ":": "shift dot", "-": "slash", ".": "dot", "/": "shift 7", "@": "alt_r semicolon", "=": "shift 0", "_": "shift slash", "\\": "grave_accent"} # tastiera italiana
cmd("qmp_capabilities"); tasti("ret"); time.sleep(4)
for p in sys.argv[1:]:
    if p[:2] == "t:": [tasti(*IT.get(c, f"shift {c.lower()}" if c.isupper() else c).split()) for c in p[2:]]
    elif p[:2] == "k:": tasti(*p[2:].split("+"))
    elif p[:2] == "c:":
        x, y = map(int, p[2:].split(","))
        muovi(-1600, 1000); muovi(x, y - 799); time.sleep(0.3) # dall'angolo in basso: quello in alto apre la panoramica
        for giu in (True, False):
            eventi(("btn", {"button": "left", "down": giu})); time.sleep(0.3)
    elif p[:2] == "f:": cmd("screendump", {"filename": f"build/win-app-{p[2:]}.ppm", "device": "vgpu"})
    else: time.sleep(float(p))
P
kill $pid 2>/dev/null; wait $pid 2>/dev/null
for i in build/win-app-*.ppm; do [ -f "$i" ] && python3 -c "import sys; from PIL import Image; Image.open(sys.argv[1]).save(sys.argv[1][:-3] + 'png')" "$i"; done
rm -f build/win-app-*.ppm build/win-app-disco.img build/win-app.sock
! grep -aE "PANIC|ECCEZIONE" $log
