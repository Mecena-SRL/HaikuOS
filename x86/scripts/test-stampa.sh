#!/usr/bin/env bash
# Stampa senza driver in QEMU (docs/peripheral-classes.md, §9): stampanti USB finte (usbredir) collegate a
# macchina accesa; Ctrl+P su un documento e su una foto, la stampante che resta senza carta e che si
# stacca a metà, quella solo grigia (URF), quella senza IPP. Le pagine arrivate si leggono con `leggi-raster.py`.
# Requisiti: qemu-system-x86_64 con usb-redir, python3 con PIL. Usa build/haikuos.img (scripts/build.sh).
# Risultati in build/stampa: schermate e pagine in PNG. INOLTRA=host:porta manda i lavori a una stampante IPP.
set -uo pipefail
cd "$(dirname "$0")/.."
[ -f build/haikuos.img ] || bash scripts/build.sh >/dev/null || exit 1
D=build/stampa; rm -rf $D; mkdir -p $D
PIDS=()
finta() { python3 scripts/usb-stampante-finta.py $D/$1.sock $D/$1 "${@:2}" >$D/$1.txt 2>&1 & PIDS+=($!); }
finta a ${INOLTRA:+--inoltra $INOLTRA}
finta b --grigia
finta c --vecchia
finta d --carta 40000
for _ in $(seq 50); do [ -S $D/a.sock ] && [ -S $D/b.sock ] && [ -S $D/c.sock ] && [ -S $D/d.sock ] && break; sleep 0.1; done
CH=(); for n in a b c d; do CH+=(-chardev "socket,id=$n,path=$D/$n.sock"); done
timeout 240 qemu-system-x86_64 -snapshot -drive file=build/haikuos.img,format=raw,if=ide,index=0,media=disk \
  -smp 2 -m 768M -display none -no-reboot -serial file:$D/log -qmp unix:$D/qmp,server,nowait \
  -vga none -device virtio-gpu-pci,id=vgpu,xres=1280,yres=800 -device qemu-xhci,id=xhci "${CH[@]}" >/dev/null 2>$D/qemu.err &
pid=$!
trap 'kill $pid "${PIDS[@]}" 2>/dev/null' EXIT
sleep 1; kill -0 $pid 2>/dev/null || { echo "FALLITO avvio di QEMU:"; cat $D/qemu.err; exit 1; }
for _ in $(seq 1 200); do grep -aqF -e "[desk] scrivania pronta" -e "[PANIC]" $D/log 2>/dev/null && break; sleep 0.5; done
D=$D python3 - <<'P'
import json, os, socket, time
D = os.environ["D"]
s = socket.socket(socket.AF_UNIX); s.connect(f"{D}/qmp"); f = s.makefile("rw"); f.readline()
def cmd(c, a=None):
    f.write(json.dumps({"execute": c, **({"arguments": a} if a else {})}) + "\n"); f.flush()
    while "return" not in (r := json.loads(f.readline())) and "error" not in r: pass
    if "error" in r: print("QMP:", r["error"]["desc"])
def keys(*k): cmd("send-key", {"keys": [{"type": "qcode", "data": x} for x in k]}); time.sleep(0.25)
def aspetta(t, volte=1, secondi=60):
    for _ in range(secondi * 5):
        if open(f"{D}/log", errors="replace").read().count(t) >= volte: return True
        time.sleep(0.2)
    print("mai visto:", t)
def foto(n): cmd("screendump", {"filename": f"{D}/{n}.ppm", "device": "vgpu"})
def collega(n): cmd("device_add", {"driver": "usb-redir", "id": "u" + n, "chardev": n, "bus": "xhci.0"})
def stacca(n, k): cmd("device_del", {"id": "u" + n}); aspetta("staccato un dispositivo", k)
def apri(nome):
    keys("meta_l"); time.sleep(0.5); [keys(c) for c in nome]; time.sleep(0.5); keys("ret"); time.sleep(5)
cmd("qmp_capabilities")
keys("ret"); aspetta("[ok] accesso"); time.sleep(1)
apri("leggimi"); keys("ctrl", "p"); time.sleep(0.5); foto("1-nessuna")
collega("a"); aspetta("Raster { format: PwgRaster"); time.sleep(0.7); foto("2-pronta")
keys("ret"); time.sleep(0.4); foto("3-stampo"); aspetta("risposta al lavoro"); time.sleep(1); foto("4-fatto")
apri("cartolina"); keys("ret"); time.sleep(3); keys("ctrl", "p"); time.sleep(0.4); foto("5-foto"); keys("ret"); aspetta("risposta al lavoro", 2)
stacca("a", 1); collega("b"); aspetta("format: Urf"); time.sleep(0.5)
keys("ctrl", "p"); time.sleep(0.4); keys("ret"); aspetta("risposta al lavoro", 3)
stacca("b", 2); collega("c"); aspetta("solo riconosciuta"); time.sleep(0.5)
keys("ctrl", "p"); time.sleep(0.5); foto("6-vecchia"); keys("ret"); keys("esc")
# Finisce la carta: la scrivania resta viva, e staccarla chiude il lavoro.
stacca("c", 3); collega("d"); aspetta("Raster { format: PwgRaster", 2); time.sleep(0.5)
keys("ctrl", "p"); time.sleep(0.4); keys("ret"); time.sleep(8); foto("7-carta")
stacca("d", 4); time.sleep(1); foto("8-staccata")
apri("leggimi"); foto("9-viva")
P
python3 - <<'P'
import glob
from PIL import Image
for p in glob.glob("build/stampa/*.ppm"): Image.open(p).save(p[:-3] + "png")
P
rm -f $D/*.ppm
kill $pid 2>/dev/null; wait $pid 2>/dev/null
grep -aE "^\[stampa\]|PANIC" $D/log; cat $D/[abcd].txt
echo "--- verifica ---"
fail=0
ok() { if eval "$2"; then echo "OK    $1"; else echo "FALLITO $1"; fail=1; fi; }
log() { grep -aqF -- "$1" $D/log; }
for l in a/lavoro-1 a/lavoro-2 b/lavoro-1; do
  [ -n "${INOLTRA:-}" ] && [ "${l%%/*}" = a ] && continue
  python3 scripts/leggi-raster.py $D/$l.ras $D/$(echo $l | tr / -) >$D/$l.txt 2>&1; ok "$l si legge fino in fondo" "[ $? = 0 ]"
  sed "s/^/      /" $D/$l.txt
done
if [ -z "${INOLTRA:-}" ]; then
  ok "documento a colori, A4 a 300 dpi" "grep -q '2480x3507 a 300 dpi, 24 bit, colore 19, foglio iso_a4_210x297mm' $D/a/lavoro-1.txt"
  ok "il documento ha del testo e molto bianco" "grep -qE 'pagina 1: [0-9]\.[1-9]%' $D/a/lavoro-1.txt"
  ok "la foto riempie il foglio" "python3 scripts/leggi-raster.py $D/a/lavoro-2.ras | grep -qE 'inchiostro pagina 1: [3-9][0-9]'"
fi
ok "stampante grigia: URF a 8 bit" "grep -q '8 bit, URF' $D/b/lavoro-1.txt"
ok "stampante senza IPP nominata" "log '\"Prova 1284\": senza IPP, solo riconosciuta'"
ok "carta finita: il lavoro resta a metà" "grep -q 'carta finita' $D/d.txt && [ ! -e $D/d/lavoro-1.ras ]"
ok "nessun comando vendor" "! grep -q VENDOR $D/[abcd].txt"
ok "nessun panico" "! log '[PANIC]'"
exit $fail
