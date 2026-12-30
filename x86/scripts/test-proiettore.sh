#!/usr/bin/env bash
# Proiettore isolato: un filmato su una chiavetta ext4 si apre dalla ricerca e si guarda da dov'è, a pezzi. Nel filmato
# (web/testdata/video/barra.webm, 480×120) la barra cresce di 40 pixel al secondo e la nota sale di 100 Hz al secondo da 500: tutte
# e due dicono che ora è, e si confrontano quattro volte. Poi pausa (silenzio), un salto con la freccia e di nuovo il confronto.
# Schermate build/proiettore-N.png, suono build/proiettore.wav. Usa build/haikuos.img (scripts/build.sh).
# FILM=… guarda un altro filmato fatto allo stesso modo, col nome che comincia per «barra».
set -uo pipefail
cd "$(dirname "$0")/.."
d=$(mktemp -d); cp "${FILM:-../web/testdata/video/barra.webm}" "$d/"
rm -f build/proiettore.usb; truncate -s 96M build/proiettore.usb
mke2fs -qF -t ext4 -L CINEMA -d "$d" build/proiettore.usb || { echo "FALLITO mke2fs"; exit 1; }
rm -rf "$d"
log=build/proiettore.log; rm -f "$log" build/proiettore-qmp.sock
timeout 300 qemu-system-x86_64 -snapshot -drive file=build/haikuos.img,format=raw,if=ide,index=0,media=disk -m 1G -smp 4 -display none \
  -no-reboot -serial file:"$log" -qmp unix:build/proiettore-qmp.sock,server,nowait -vga none -device virtio-gpu-pci,id=vgpu,xres=1280,yres=800 \
  -device qemu-xhci,id=xhci -drive file=build/proiettore.usb,format=raw,if=none,id=u -device usb-storage,bus=xhci.0,drive=u \
  -audiodev wav,id=snd,path=build/proiettore.wav,timer-period=1000 -device ich9-intel-hda -device hda-output,audiodev=snd \
  -rtc base=utc -nic none >/dev/null 2>&1 & pid=$!
for _ in $(seq 1 400); do grep -qF -e "[desk] scrivania pronta" -e "[PANIC]" "$log" 2>/dev/null && break; sleep 0.5; done
python3 - "$log" <<'P'
import array, json, os, socket, sys, time
from PIL import Image
s = socket.socket(socket.AF_UNIX); s.connect("build/proiettore-qmp.sock"); f = s.makefile("rw"); f.readline()
def cmd(c, a=None):
    f.write(json.dumps({"execute": c, **({"arguments": a} if a else {})}) + "\n"); f.flush()
    while "return" not in (r := json.loads(f.readline())) and "error" not in r: pass
def keys(*k): cmd("send-key", {"keys": [{"type": "qcode", "data": x} for x in k]}); time.sleep(0.15)
def shot(n):
    cmd("screendump", {"filename": "build/proiettore.ppm", "device": "vgpu"}); i = Image.open("build/proiettore.ppm").convert("RGB"); i.save(f"build/proiettore-{n}.png"); return i
def wait(t):
    end = time.time() + 60
    while t not in open(sys.argv[1], errors="replace").read() and time.time() < end: time.sleep(0.3)
def suono(at):
    b = open("build/proiettore.wav", "rb").read()
    ch, hz = b[22], int.from_bytes(b[24:28], "little")
    k = (at - 44) // (2 * ch) * 2 * ch + 44
    x = array.array("h", b[k - 2 * ch * (hz // 20) : k + 2 * ch * (hz // 20)])[::ch]
    z = [j - x[j] / (x[j + 1] - x[j]) for j in range(len(x) - 1) if x[j] < 0 <= x[j + 1]]
    return (len(z) - 1) * hz / (z[-1] - z[0]) if len(z) > 9 and max(x) > 500 else 0
cmd("qmp_capabilities")
keys("ret"); wait("[usb] chiavetta CINEMA"); time.sleep(3)
keys("meta_l"); [keys(c) for c in "barra"]; time.sleep(1); shot("cerca"); keys("ret"); time.sleep(4)
shot("chiede")
# «Chiede di: usare le casse»: Invio consente.
keys("ret"); time.sleep(3)
bad = 0
def confronta(n):
    global bad
    at = os.path.getsize("build/proiettore.wav")
    i = shot(n)
    time.sleep(0.2)
    # Un punto del video è grigio puro, dello sfondo no: la riga che ne ha di più è quella buona.
    W, H = i.size
    grigi = lambda y: [p[0] for p in (i.getpixel((x, y)) for x in range(W)) if max(p) - min(p) < 3 and (p[0] > 200 or 20 <= p[0] <= 40)]
    riga = max((grigi(y) for y in range(H // 4, H * 3 // 4, 20)), key=len)
    largo = max(1, len(riga))
    img = sum(v > 200 for v in riga) * 480 / largo / 40
    fr = suono(at); snd = (fr - 500) / 100
    ok = fr and abs(img - snd) < 0.12
    bad += not ok
    print(f"immagine a {img:.2f} s, suono a {snd:.2f} s ({fr:.0f} Hz), scarto {1000 * (img - snd):+.0f} ms{'' if ok else '  FUORI TEMPO'}")
for n in range(1, 5): confronta(n); time.sleep(0.6)
keys("spc"); time.sleep(1.5); shot("pausa")
b = open("build/proiettore.wav", "rb").read()[-20000:]
q = max(map(abs, array.array("h", b[: len(b) // 2 * 2])))
print("in pausa:", "silenzio" if q < 60 else f"picco {q}")
keys("left"); time.sleep(1); shot("salto"); keys("spc"); time.sleep(2.5); confronta(5)
keys("f"); time.sleep(1.5); shot("pieno")
sys.exit(bad > 0 or q >= 60)
P
rc=$?
kill $pid 2>/dev/null; wait $pid 2>/dev/null
grep -aE "PANIC|ECCEZIONE" "$log" && rc=1
grep -a "proiettore\|Proiettore\|\[iso\]" "$log" | tail -8
[ $rc = 0 ] && echo "[ok] Proiettore" || { echo "[ERRORE] Proiettore"; exit 1; }
