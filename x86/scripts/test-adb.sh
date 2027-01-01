#!/usr/bin/env bash
# Il comando `adb` del Terminale in QEMU (docs/peripheral-classes.md, §11) con un telefono finto
# (`usb-telefono-finto.py`): il permesso, i comandi, un file preso e rimandato, un'app installata, la chiave
# riconosciuta dopo aver staccato il cavo, un telefono vecchio, il cavo staccato a metà. Prima, se c'è il vero
# `adb`, si controlla che il finto vada bene anche a lui.
# Usa build/haikuos.img (scripts/build.sh). Requisiti: qemu-system-x86_64 con usb-redir, python3 con PIL.
set -uo pipefail
cd "$(dirname "$0")/.."
[ -f build/haikuos.img ] || bash scripts/build.sh >/dev/null || exit 1
D=$PWD/build/adb; rm -rf $D; mkdir -p $D
fail=0
ok() { if eval "$2"; then echo "OK    $1"; else echo "FALLITO $1"; fail=1; fi; }
if command -v adb >/dev/null; then
  python3 scripts/usb-telefono-finto.py --rete 5601 >$D/vero.txt 2>&1 & vero=$!
  sleep 0.5
  (cd $D; export HOME=$D ANDROID_USER_HOME=$D ANDROID_ADB_SERVER_PORT=5099; T="timeout 15 adb -s 127.0.0.1:5601"
    timeout 15 adb connect 127.0.0.1:5601; sleep 1; $T shell non-esiste; echo "codice $?"
    $T pull /sdcard/grande.bin g.bin; $T push g.bin /sdcard/copia.bin; $T pull /sdcard/copia.bin c.bin; cmp g.bin c.bin && echo uguali
    timeout 5 adb kill-server) >$D/vero-adb.txt 2>&1
  kill $vero 2>/dev/null; wait $vero 2>/dev/null
  ok "il telefono finto va bene al vero adb" "grep -q 'codice 127' $D/vero-adb.txt && grep -q uguali $D/vero-adb.txt"
else
  echo "      adb non installato: il finto non è confrontato"
fi
python3 scripts/usb-telefono-finto.py $D/a.sock --consenso 4 >$D/a.txt 2>&1 & A=$!
python3 scripts/usb-telefono-finto.py $D/b.sock --vecchio --solo-adb >$D/b.txt 2>&1 & B=$!
python3 scripts/usb-telefono-finto.py $D/c.sock --muto >$D/c.txt 2>&1 & C=$!
for _ in $(seq 50); do [ -S $D/a.sock ] && [ -S $D/b.sock ] && [ -S $D/c.sock ] && break; sleep 0.1; done
timeout 280 qemu-system-x86_64 -snapshot -drive file=build/haikuos.img,format=raw,if=ide,index=0,media=disk \
  -smp 2 -m 768M -display none -no-reboot -serial file:$D/log -qmp unix:$D/qmp,server,nowait \
  -vga none -device virtio-gpu-pci,id=vgpu,xres=1280,yres=800 -device qemu-xhci,id=xhci \
  -chardev socket,id=a,path=$D/a.sock -chardev socket,id=b,path=$D/b.sock -chardev socket,id=c,path=$D/c.sock >/dev/null 2>$D/qemu.err &
pid=$!
trap 'kill $pid $A $B $C 2>/dev/null' EXIT
sleep 1; kill -0 $pid 2>/dev/null || { echo "FALLITO avvio di QEMU:"; cat $D/qemu.err; exit 1; }
for _ in $(seq 1 200); do grep -aqF -e "[desk] scrivania pronta" -e "[PANIC]" $D/log 2>/dev/null && break; sleep 0.5; done
D=$D python3 - <<'P'
import json, os, socket, time
from PIL import Image, ImageChops
D = os.environ["D"]
s = socket.socket(socket.AF_UNIX); s.connect(f"{D}/qmp"); f = s.makefile("rw"); f.readline()
def cmd(c, a=None):
    f.write(json.dumps({"execute": c, **({"arguments": a} if a else {})}) + "\n"); f.flush()
    while "return" not in (r := json.loads(f.readline())) and "error" not in r: pass
    if "error" in r: print("QMP:", r["error"]["desc"])
def keys(*k): cmd("send-key", {"keys": [{"type": "qcode", "data": x} for x in k], "hold-time": 30}); time.sleep(0.06)
IT = {" ": ("spc",), "/": ("shift", "7"), ".": ("dot",), "-": ("slash",), ";": ("shift", "comma"), ">": ("shift", "less"), "&": ("shift", "6"), "_": ("shift", "slash")}
def scrivi(t):
    for c in t: keys(*IT.get(c, (c,) if not c.isupper() else ("shift", c.lower())))
    keys("ret")
def aspetta(file, t, volte=1, secondi=20):
    for _ in range(secondi * 5):
        if open(f"{D}/{file}", errors="replace").read().count(t) >= volte: return True
        time.sleep(0.2)
    print("mai visto:", t)
def foto(n):
    cmd("screendump", {"filename": f"{D}/s.ppm", "device": "vgpu"}); Image.open(f"{D}/s.ppm").save(f"{D}/{n}.png"); os.unlink(f"{D}/s.ppm")
def collega(n, ancora=False):
    # QEMU butta la presa insieme al dispositivo staccato.
    if ancora: cmd("chardev-add", {"id": n, "backend": {"type": "socket", "data": {"addr": {"type": "unix", "data": {"path": f"{D}/{n}.sock"}}, "server": False}}})
    cmd("device_add", {"driver": "usb-redir", "id": "u" + n, "chardev": n, "bus": "xhci.0"})
cmd("qmp_capabilities")
keys("ret"); aspetta("log", "[ok] accesso"); time.sleep(1)
keys("meta_l"); time.sleep(0.5); [keys(c) for c in "terminale"]; time.sleep(0.5); keys("ret"); time.sleep(4)
scrivi("adb devices"); time.sleep(0.5)
collega("a"); aspetta("log", "debug USB acceso"); time.sleep(1)
open(f"{D}/prima.txt", "w").write(open(f"{D}/a.txt").read())  # collegato e basta: non deve aver detto niente
scrivi("adb shell getprop ro.product.model"); time.sleep(0.8); foto("0-chiave")
# La chiave nasce su un altro core: intanto l'Indice si apre.
keys("meta_l"); time.sleep(1); foto("0-viva"); intanto = "chiave nuova" not in open(f"{D}/log", errors="replace").read(); keys("esc")
d = ImageChops.difference(*(Image.open(f"{D}/0-{n}.png").convert("L") for n in ("chiave", "viva"))).point(lambda v: 255 * (v > 20)).histogram()[255]
open(f"{D}/viva.txt", "w").write(f"{'intanto' if intanto else 'dopo'} {'mossa' if d > 50000 else 'ferma'} {d}\n")
aspetta("a.txt", "chiave di"); time.sleep(1); foto("1-consenso")
aspetta("a.txt", "getprop"); time.sleep(1)
scrivi("adb shell non-esiste; echo codice"); time.sleep(1)
scrivi("adb pull /sdcard/grande.bin"); aspetta("a.txt", "apre sync:"); time.sleep(6)
scrivi("adb push grande.bin /sdcard/copia.bin"); aspetta("a.txt", "ricevuto /sdcard/copia.bin 3000000")
scrivi("adb pull /sdcard/manca; adb pull /sdcard/pari.bin"); time.sleep(2)
scrivi("adb push grande.bin /system/no"); time.sleep(1.5)
scrivi("ls > f.txt; zip f.txt; mv f.zip app.apk; adb install app.apk"); aspetta("a.txt", "installato"); time.sleep(1); foto("2-comandi")
cmd("device_del", {"id": "ua"}); aspetta("log", "staccato un dispositivo"); time.sleep(1.5)
collega("a", True); aspetta("log", "debug USB acceso", 2); time.sleep(1)
scrivi("clear"); scrivi("adb shell echo di nuovo"); aspetta("a.txt", "firma riconosciuta"); time.sleep(1.5)
# Un comando che non finisce: Ctrl+C lo lascia, il telefono resta usabile. Poi il cavo si stacca a metà.
scrivi("adb shell dorme"); aspetta("a.txt", "raw:dorme"); keys("ctrl", "c"); aspetta("a.txt", "chiude"); time.sleep(0.5)
scrivi("adb shell echo dopo"); time.sleep(1.5)
scrivi("adb shell dorme"); aspetta("a.txt", "raw:dorme", 2); time.sleep(0.5)
cmd("device_del", {"id": "ua"}); aspetta("log", "staccato un dispositivo", 2); time.sleep(1.5)
collega("b"); aspetta("log", "debug USB acceso", 3); time.sleep(1)
scrivi("adb shell echo vecchio"); aspetta("b.txt", "apre shell:echo vecchio"); time.sleep(1.5)
scrivi("adb devices"); time.sleep(1); foto("3-fine")
# Staccato mentre gli si chiedono le memorie: non si aspettano otto secondi.
cmd("device_del", {"id": "ub"}); aspetta("log", "staccato un dispositivo", 3); time.sleep(1)
collega("c"); aspetta("c.txt", "chiede le memorie"); cmd("device_del", {"id": "uc"}); aspetta("log", "staccato un dispositivo", 4)
P
grep -aE "^\[adb\]|^\[ptp\]|PANIC" $D/log; cat $D/a.txt
echo "--- verifica ---"
t() { grep -aqF -- "$1" $D/$2; }
ok "collegarlo non gli dice niente" "[ -s $D/prima.txt ] && ! grep -q 'si presenta' $D/prima.txt"
ok "chiave pubblica giusta, col nome haikuos" "t 'chiave di haikuos giusta' a.txt"
ok "fotocamera e debug sullo stesso cavo" "t 'sessione aperta' log"
ok "comando" "t 'getprop ro.product.model' a.txt"
ok "file preso e rimandato, lungo uguale" "t 'ricevuto /sdcard/copia.bin 3000000' a.txt"
ok "app mandata e installata" "grep -qE 'installato /data/local/tmp/haikuos.apk [1-9]' $D/a.txt"
ok "la scrivania va avanti mentre nasce la chiave" "grep -q 'intanto mossa' $D/viva.txt"
ok "staccato a metà di una richiesta: niente attesa" "t 'elenco fallito (Xfer(Io))' log && ! t 'Xfer(Timeout)' log"
ok "chiave salvata: la seconda volta non chiede" "[ \$(grep -c 'chiave di' $D/a.txt) = 1 ] && t 'firma riconosciuta' a.txt"
ok "dopo Ctrl+C il telefono si usa ancora" "t 'raw:echo dopo' a.txt"
ok "telefono vecchio, senza fotocamera" "t 'apre shell:echo vecchio' b.txt"
ok "trasferimenti della forma giusta" "! grep -qE 'FORMA|SCONOSCIUTO|SENZA PERMESSO|Traceback' $D/a.txt $D/b.txt"
ok "nessun comando vendor" "! grep -q VENDOR $D/a.txt $D/b.txt"
ok "nessun panico" "! t '[PANIC]' log"
exit $fail
