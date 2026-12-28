#!/usr/bin/env bash
# Un filmato in una pagina, col suono: parte col clic, e immagini e suono vanno insieme. Nel filmato
# (web/testdata/video/barra.webm) la barra cresce di 40 pixel al secondo e la nota sale di 100 Hz al
# secondo da 500: tutte e due dicono che ora è. Si confrontano cinque volte (schermate build/film-N.png,
# suono build/film.wav). Kernel di prova: quello di test-web.sh. L'orologio è alle 11 di domani: di sera il foglio è scuro
# come il filmato, e i certificati di prova valgono da adesso.
set -uo pipefail
cd "$(dirname "$0")/.."
. scripts/certs.sh
[ -f build/web-kernel.ok ] || { KERNEL_FEATURES=web-test ./scripts/build.sh >/dev/null 2>&1 || { echo "FALLITO build"; exit 1; }; cp build/haikuos.img build/web.img; touch build/web-kernel.ok; }
d=$(mktemp -d); cp ../web/testdata/video/barra.webm "$d/"
echo '<!doctype html><title>Film</title><body style="margin:0;background:#fff"><video controls src="barra.webm" width="960" height="240"></video>' > "$d/film.html"
python3 -m http.server -d "$d" 8099 >/dev/null 2>&1 & web=$!
GITHUB_FINTO=8099 python3 scripts/web-bridge.py $T/srv.pem $T/srv.key > build/web-bridge.log 2>&1 & br=$!
log=build/film.log; rm -f "$log" build/film-qmp.sock
timeout 300 qemu-system-x86_64 -snapshot -drive file=build/web.img,format=raw,if=ide,index=0,media=disk -m 512M -smp 2 -display none \
  -no-reboot -serial file:"$log" -qmp unix:build/film-qmp.sock,server,nowait -vga none -device virtio-gpu-pci,id=vgpu,xres=1280,yres=800 \
  -audiodev wav,id=snd,path=build/film.wav,timer-period=1000 -device ich9-intel-hda -device hda-output,audiodev=snd \
  -rtc base="$(date -u -d tomorrow +%F)T11:00:00" -netdev user,id=n0 -device virtio-net-pci,netdev=n0 >/dev/null 2>&1 & pid=$!
for _ in $(seq 1 600); do grep -qF -e "[desk] scrivania pronta" -e "[PANIC]" "$log" 2>/dev/null && break; sleep 0.5; done
python3 - <<'P'
import array, json, math, os, socket, sys, time
from PIL import Image
s = socket.socket(socket.AF_UNIX); s.connect("build/film-qmp.sock"); f = s.makefile("rw"); f.readline()
def cmd(c, a=None):
    f.write(json.dumps({"execute": c, **({"arguments": a} if a else {})}) + "\n"); f.flush()
    while "return" not in (r := json.loads(f.readline())) and "error" not in r: pass
def keys(*k): cmd("send-key", {"keys": [{"type": "qcode", "data": x} for x in k]}); time.sleep(0.15)
def write(t):
    for c in t: keys(*{".": ["dot"], "/": ["shift", "7"], ":": ["shift", "dot"]}.get(c, [c]))
def shot(n):
    cmd("screendump", {"filename": "build/film.ppm", "device": "vgpu"}); i = Image.open("build/film.ppm").convert("L"); i.save(f"build/film-{n}.png"); return i
def rel(x, y): cmd("input-send-event", {"events": [{"type": "rel", "data": {"axis": a, "value": v}} for a, v in (("x", x), ("y", y))]}); time.sleep(0.05)
def click():
    for b in (True, False): cmd("input-send-event", {"events": [{"type": "btn", "data": {"button": "left", "down": b}}]}); time.sleep(0.2)
cmd("qmp_capabilities")
keys("ret"); time.sleep(4)
keys("meta_l"); write("browser"); keys("ret"); time.sleep(3)
keys("ctrl", "l"); write("http://github.prova/film.html"); keys("ret"); time.sleep(8)
# Il filmato fermo è un rettangolo grigio scuro: il puntatore, che parte dal centro dello schermo, ci sale sopra.
i = shot(0)
W, H = i.size
ys = [y for y in range(0, H, 4) if sum(24 <= i.getpixel((x, y)) <= 36 for x in range(0, W, 4)) > 200]
if not ys: sys.exit("filmato non trovato (build/film-0.png)")
y0 = (ys[0] + ys[-1]) // 2
# Il filmato è largo 960: si misura dal bordo destro, perché a sinistra la barra è già cominciata.
x0 = max(x for x in range(W) if 24 <= i.getpixel((x, y0)) <= 36) + 1 - 960
for _ in range((H // 2 - y0) // 10): rel(0, -10)
click()
bad = 0
for n in range(1, 6):
    time.sleep(1.3)
    at = os.path.getsize("build/film.wav")
    i = shot(n)
    row = [i.getpixel((x, y0)) for x in range(W)]
    img = sum(v > 200 for v in row[x0 : x0 + 960]) / 80
    time.sleep(0.2)
    b = open("build/film.wav", "rb").read()
    ch, hz = b[22], int.from_bytes(b[24:28], "little")
    k = (at - 44) // (2 * ch) * 2 * ch + 44
    x = array.array("h", b[k - 2 * ch * (hz // 20) : k + 2 * ch * (hz // 20)])[::ch]
    # Frequenza dal primo all'ultimo passaggio per lo zero.
    z = [j - x[j] / (x[j + 1] - x[j]) for j in range(len(x) - 1) if x[j] < 0 <= x[j + 1]]
    fr = (len(z) - 1) * hz / (z[-1] - z[0]) if len(z) > 9 and max(x) > 500 else 0
    snd = (fr - 500) / 100
    ok = fr and abs(img - snd) < 0.08 # qui un fotogramma costa quasi 30 ms di disegno
    bad += not ok
    print(f"immagine a {img:.2f} s, suono a {snd:.2f} s ({fr:.0f} Hz), scarto {1000 * (img - snd):+.0f} ms{'' if ok else '  FUORI TEMPO'}")
click(); time.sleep(0.6)
b = open("build/film.wav", "rb").read()[-20000:]
q = max(map(abs, array.array("h", b[: len(b) // 2 * 2])))
print("in pausa:", "silenzio" if q < 60 else f"picco {q}")
sys.exit(bad > 0 or q >= 60)
P
rc=$?
kill $pid $br $web 2>/dev/null; wait $pid 2>/dev/null; rm -rf "$d"
grep -aE "PANIC" "$log" && rc=1
[ $rc = 0 ] && echo "[ok] filmato col suono" || { echo "[ERRORE] filmato"; exit 1; }
