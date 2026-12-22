#!/usr/bin/env bash
# Gli strumenti registrati di Diapason nel kernel vero (docs/diapason.md §4): si apre «Vento di mare», si clicca
# «Scarica quello vero» sotto il suono del pianoforte, il file arriva a tratti e resta sul disco; dopo un riavvio
# gli strumenti sono già lì e il brano suona con quelli. Uso: test-suoni.sh strumenti.tar (quello della release).
# Immagini in build/suoni-*.png, suono in build/suoni.wav.
set -uo pipefail
cd "$(dirname "$0")/.."
. scripts/certs.sh
export HAIKU_SUONI=http://github.prova/strumenti.tar
[ -n "${PRONTO:-}" ] || KERNEL_FEATURES=web-test ./scripts/build.sh >/dev/null 2>&1 || { echo "FALLITO build"; exit 1; }
# Come GitHub: l'indirizzo della release rimanda a uno firmato, che dà il tratto chiesto.
python3 - "$1" > build/suoni-server.log 2>&1 <<'P' &
import http.server, sys
dati = open(sys.argv[1], "rb").read()
class H(http.server.BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"
    def do_GET(self):
        if "firma" not in self.path:
            self.send_response(302); self.send_header("Location", "/vero?firma=1"); self.send_header("Content-Length", "0"); self.end_headers(); return
        a, b = map(int, self.headers["Range"].split("=")[1].split("-")); d = dati[a:b + 1]
        self.send_response(206); self.send_header("Content-Range", f"bytes {a}-{b}/{len(dati)}"); self.send_header("Content-Length", str(len(d))); self.end_headers(); self.wfile.write(d)
http.server.ThreadingHTTPServer(("127.0.0.1", 8097), H).serve_forever()
P
sv=$!
GITHUB_FINTO=8097 python3 scripts/web-bridge.py $T/srv.pem $T/srv.key > build/suoni-ponte.log 2>&1 & br=$!
disk=build/suoni.img; rm -f $disk; truncate -s 256M $disk
for giro in 1 2; do
  rm -f build/suoni.sock build/suoni-$giro.log
  timeout 900 qemu-system-x86_64 -snapshot -drive file=build/haikuos.img,format=raw,if=ide,index=0,media=disk \
    -drive file=$disk,format=raw,if=ide,index=1,media=disk,snapshot=off -m 1024M -smp 2 -display none -no-reboot \
    -serial file:build/suoni-$giro.log -qmp unix:build/suoni.sock,server,nowait -vga none -device virtio-gpu-pci,id=vgpu,xres=1440,yres=900 \
    -rtc base=utc -netdev user,id=n0 -device virtio-net-pci,netdev=n0 \
    -audiodev wav,id=snd0,path=build/suoni.wav,timer-period=1000 -device ich9-intel-hda -device hda-output,audiodev=snd0 >/dev/null 2>&1 &
  pid=$!
  for _ in $(seq 1 600); do grep -qF -e "[desk] scrivania pronta" -e "[PANIC]" build/suoni-$giro.log 2>/dev/null && break; sleep 0.5; done
  python3 - $giro "${X:-0}" "${Y:-0}" "${ATTESA:-60}" <<'P'
import json, socket, sys, time
giro, x, y, attesa = map(int, sys.argv[1:])
s = socket.socket(socket.AF_UNIX); s.connect("build/suoni.sock"); f = s.makefile("rw"); f.readline()
def cmd(c, a=None):
    f.write(json.dumps({"execute": c, **({"arguments": a} if a else {})}) + "\n"); f.flush()
    while "return" not in (r := json.loads(f.readline())) and "error" not in r: pass
def keys(*k): cmd("send-key", {"keys": [{"type": "qcode", "data": x} for x in k]}); time.sleep(0.4)
def shot(n): cmd("screendump", {"filename": f"build/suoni-{giro}{n}.ppm", "device": "vgpu"})
def vai(x, y): # dal centro dello schermo, a passi piccoli
    while x or y:
        a, b = max(-20, min(20, x)), max(-20, min(20, y))
        cmd("input-send-event", {"events": [{"type": "rel", "data": {"axis": n, "value": v}} for n, v in (("x", a), ("y", b)) if v]}); time.sleep(0.08); x -= a; y -= b
def clic():
    for giu in (True, False): cmd("input-send-event", {"events": [{"type": "btn", "data": {"button": "left", "down": giu}}]}); time.sleep(0.3)
cmd("qmp_capabilities")
keys("ret"); time.sleep(4)
keys("meta_l"); [keys(c) for c in "diapason"]; keys("ret"); time.sleep(5)
keys("right"); keys("ret"); time.sleep(3)
[keys("down") for _ in range(5)]; time.sleep(1); shot("a")
if giro == 1:
    vai(x, y); time.sleep(1); shot("b"); clic(); time.sleep(4); shot("c"); time.sleep(attesa); shot("d")
else:
    time.sleep(attesa); shot("b"); [keys("right") for _ in range(12)]; keys("spc"); time.sleep(20); shot("c"); keys("spc")
P
  kill $pid 2>/dev/null; wait $pid 2>/dev/null
done
kill $sv $br 2>/dev/null
python3 -c "
import glob
from PIL import Image
[Image.open(f).save(f[:-3] + 'png') for f in glob.glob('build/suoni-*.ppm')]"
rm -f build/suoni-*.ppm $disk build/suoni.sock
cat build/suoni-server.log | sed 's/.*\"GET/GET/' | sort | uniq -c | head -4; grep -ahE "PANIC|guasto" build/suoni-[12].log && exit 1 || exit 0
