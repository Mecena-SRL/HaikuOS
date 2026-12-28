#!/usr/bin/env bash
# Fotocamera USB (PTP/MTP) in QEMU, collegata a macchina accesa dietro un hub: `usb-mtp` in sola lettura
# su una cartella con DCIM, e le foto in Immagini. Poi si stacca e si ricollega (docs/peripheral-classes.md, §8). Usa build/haikuos.img (scripts/build.sh).
# Requisiti: qemu-system-x86_64, python3 con PIL. Schermate: build/ptp-1.png (Foto).
set -uo pipefail
cd "$(dirname "$0")/.."
[ -f build/haikuos.img ] || bash scripts/build.sh >/dev/null || exit 1
rm -rf build/ptp build/ptp.log build/ptp-qmp.sock
python3 - <<'P'
import os
from PIL import Image, ImageDraw
os.makedirs("build/ptp/DCIM/100HAIKU"); os.makedirs("build/ptp/Android/privato")
def foto(path, w, h, n, multiplo=None):
    i = Image.linear_gradient("L").resize((w, h)); z = Image.new("L", (w, h), 40 * n % 256)
    i = Image.merge("RGB", (i, z, i.transpose(Image.FLIP_TOP_BOTTOM)))
    ImageDraw.Draw(i).ellipse((w // 4, h // 4, w // 2 + n * 9, h // 2), fill=(250, 200, 40))
    i.save(path, quality=90)
    if multiplo:  # intestazione (12) + dati multiplo del pacchetto: chiude con un pacchetto vuoto
        with open(path, "ab") as f: f.write(b"\0" * (-(12 + f.tell()) % multiplo))
foto("build/ptp/DCIM/100HAIKU/IMG_0001.JPG", 640, 480, 1)
foto("build/ptp/DCIM/100HAIKU/IMG_0002.JPG", 1600, 1200, 2, 512)
foto("build/ptp/DCIM/100HAIKU/IMG_0003.JPG", 4000, 3000, 3, 65536)
open("build/ptp/DCIM/100HAIKU/ROTTA.JPG", "wb").write(b"non sono una foto")
foto("build/ptp/Android/privato/SEGRETA.JPG", 320, 240, 4)
open("build/ptp/note.txt", "w").write("ciao")
P
impronta() { (cd build/ptp && find . -type f -exec sha256sum {} + | sort); }
prima=$(impronta)
timeout 170 qemu-system-x86_64 -snapshot -drive file=build/haikuos.img,format=raw,if=ide,index=0,media=disk \
  -smp 2 -m 512M -display none -no-reboot -serial file:build/ptp.log -qmp unix:build/ptp-qmp.sock,server,nowait \
  -vga none -device virtio-gpu-pci,id=vgpu,xres=1280,yres=800 \
  -device qemu-xhci,id=xhci -device usb-hub,bus=xhci.0,port=1 >/dev/null 2>build/ptp-qemu.err &
pid=$!
sleep 1; kill -0 $pid 2>/dev/null || { echo "FALLITO avvio di QEMU:"; cat build/ptp-qemu.err; exit 1; }
for _ in $(seq 1 200); do grep -aqF -e "[desk] scrivania pronta" -e "[PANIC]" build/ptp.log 2>/dev/null && break; sleep 0.5; done
python3 - <<'P'
import json, os, socket, time
s = socket.socket(socket.AF_UNIX); s.connect("build/ptp-qmp.sock"); f = s.makefile("rw"); f.readline()
def cmd(c, a=None):
    f.write(json.dumps({"execute": c, **({"arguments": a} if a else {})}) + "\n"); f.flush()
    while "return" not in (r := json.loads(f.readline())) and "error" not in r: pass
    if "error" in r: print("QMP:", r["error"]["desc"])
def keys(*k): cmd("send-key", {"keys": [{"type": "qcode", "data": x} for x in k]}); time.sleep(0.3)
def aspetta(t, volte=1, secondi=30):
    for _ in range(secondi * 5):
        if open("build/ptp.log", errors="replace").read().count(t) >= volte: return
        time.sleep(0.2)
    print("mai visto:", t)
def collega(): cmd("device_add", {"driver": "usb-mtp", "id": "foto", "bus": "xhci.0", "port": "1.3", "rootdir": os.path.abspath("build/ptp")})
cmd("qmp_capabilities")
# Prima l'accesso, poi il dispositivo: come succede davvero.
keys("ret"); aspetta("[ok] accesso"); time.sleep(1)
collega(); aspetta("IMG_0003.JPG:"); time.sleep(1.5)
cmd("device_del", {"id": "foto"}); aspetta("staccato un dispositivo"); time.sleep(1)
collega(); aspetta("[ptp] foto trovate", 2); time.sleep(4)
keys("meta_l"); [keys(c) for c in "foto"]; keys("ret"); time.sleep(3); keys("ret"); time.sleep(4)  # il secondo Invio è il consenso
cmd("screendump", {"filename": "build/ptp-1.ppm", "device": "vgpu"})
P
kill $pid 2>/dev/null; wait $pid 2>/dev/null
python3 -c "from PIL import Image; Image.open('build/ptp-1.ppm').save('build/ptp-1.png')"
grep -aE "^\[ptp\]|usb\] p|PANIC" build/ptp.log
echo "--- verifica ---"
fail=0
check() { if grep -aqF "$1" build/ptp.log; then echo "OK    $1"; else echo "FALLITO $1"; fail=1; fi; }
manca() { if grep -aqF "$1" build/ptp.log; then echo "FALLITO c'è $1"; fail=1; else echo "OK    manca $1"; fi; }
check "[usb] piano if 0 immagini: pronto - controllo bulk-in bulk-out interrupt-in ptp"
check "sessione aperta, MTP"
check "[ptp] foto trovate: 4"
for n in 1 2 3; do check "[ptp] IMG_000$n.JPG: $(stat -c %s build/ptp/DCIM/100HAIKU/IMG_000$n.JPG) byte"; done
check "[ptp] ROTTA.JPG: formato non letto"
check "[usb] staccato un dispositivo"
for n in 1 2 3; do
  c=$(grep -acF "[ptp] IMG_000$n.JPG:" build/ptp.log)
  if [ "$c" = 1 ]; then echo "OK    IMG_000$n.JPG letta una volta sola"; else echo "FALLITO IMG_000$n.JPG letta $c volte"; fail=1; fi
done
manca "SEGRETA"
manca "[PANIC]"
if [ "$prima" = "$(impronta)" ]; then echo "OK    dispositivo non modificato"; else echo "FALLITO dispositivo modificato"; fail=1; fi
exit $fail
