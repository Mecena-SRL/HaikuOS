#!/usr/bin/env bash
# Il Browser del kernel su siti veri (docs/internet.md). Uso: test-web.sh URL [attesa_s] [nome]
# Richiede un host raggiungibile (via HTTPS_PROXY o diretto). Schermata: build/web-NOME.png.
set -uo pipefail
cd "$(dirname "$0")/.."
url=${1:-https://it.wikipedia.org/wiki/Roma}; wait=${2:-40}; name=${3:-web}
T=build/tlstest
if [ ! -f $T/ca.der ]; then
  mkdir -p $T
  o() { openssl "$@" >/dev/null 2>&1 || { echo "FALLITO openssl $1"; exit 1; }; }
  o req -x509 -newkey ec -pkeyopt ec_paramgen_curve:P-256 -nodes -keyout $T/ca.key -out $T/ca.pem -days 2 -subj "/CN=HaikuOS test CA"
  o x509 -in $T/ca.pem -outform DER -out $T/ca.der
  o req -newkey ec -pkeyopt ec_paramgen_curve:P-256 -nodes -keyout $T/srv.key -out $T/srv.csr -subj "/CN=dns.haiku.test"
  printf 'subjectAltName=DNS:aggiornamenti.haiku.test,DNS:dns.haiku.test\n' > $T/san.ext
  o x509 -req -in $T/srv.csr -CA $T/ca.pem -CAkey $T/ca.key -CAcreateserial -days 2 -extfile $T/san.ext -out $T/srv.pem
fi
[ -f build/web-kernel.ok ] || { KERNEL_FEATURES=web-test ./scripts/build.sh >/dev/null 2>&1 || { echo "FALLITO build"; exit 1; }; cp build/haikuos.img build/web.img; touch build/web-kernel.ok; }
python3 scripts/web-bridge.py $T/srv.pem $T/srv.key > build/web-bridge.log 2>&1 &
br=$!; sleep 1
log=build/web-$name.log; rm -f "$log" build/web-qmp.sock
timeout 300 qemu-system-x86_64 -snapshot -drive file=build/web.img,format=raw,if=ide,index=0,media=disk -m 512M -display none \
  -no-reboot -serial file:"$log" -qmp unix:build/web-qmp.sock,server,nowait -vga none -device virtio-gpu-pci,id=vgpu,xres=1280,yres=800 \
  -rtc base=utc -netdev user,id=n0 -device virtio-net-pci,netdev=n0 >/dev/null 2>&1 &
pid=$!
for _ in $(seq 1 600); do grep -qF -e "[desk] scrivania pronta" -e "[PANIC]" "$log" 2>/dev/null && break; sleep 0.5; done
python3 - "$url" "$wait" "$name" <<'P'
import json, socket, sys, time
url, wait, name = sys.argv[1], int(sys.argv[2]), sys.argv[3]
s = socket.socket(socket.AF_UNIX); s.connect("build/web-qmp.sock"); f = s.makefile("rw"); f.readline()
def cmd(c, a=None):
    f.write(json.dumps({"execute": c, **({"arguments": a} if a else {})}) + "\n"); f.flush()
    while "return" not in (r := json.loads(f.readline())) and "error" not in r: pass
def keys(*k): cmd("send-key", {"keys": [{"type": "qcode", "data": x} for x in k]}); time.sleep(0.15)
SPECIAL = {" ": ["spc"], ".": ["dot"], "/": ["slash"], "-": ["minus"], "_": ["shift", "minus"], "=": ["equal"], "?": ["shift", "slash"],
           ":": ["shift", "semicolon"], "&": ["shift", "7"], "%": ["shift", "5"], "#": ["shift", "3"]}
def write(t):
    for c in t: keys(*SPECIAL.get(c, [c]))
cmd("qmp_capabilities")
keys("ret"); time.sleep(4)
keys("meta_l"); write("browser"); keys("ret"); time.sleep(4)
keys("ctrl", "l"); write(url); keys("ret")
time.sleep(wait)
cmd("screendump", {"filename": f"build/web-{name}.ppm", "device": "vgpu"})
P
kill $pid $br 2>/dev/null; wait $pid 2>/dev/null
python3 -c "import sys; from PIL import Image; Image.open(sys.argv[1]).save(sys.argv[2])" build/web-$name.ppm build/web-$name.png
grep -aE "avviso|PANIC|dns" "$log" | head; grep -a "^web:" "$log" | head -5; cat build/web-bridge.log
