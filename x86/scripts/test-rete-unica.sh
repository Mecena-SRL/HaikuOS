#!/usr/bin/env bash
# Rete unica (docs/rete-fusione.md): tre schede (rtl8139, pcnet, igb) su tre reti, fuse dal kernel;
# Impostazioni › Rete mostra la rete unica e ogni scheda. Richiede build/haikuos.img.
# Disco nuovo: sblocco, Super, «impostazioni», Invio; Esc salta il primo avvio;
# cerca «rete» e Invio apre il pannello Rete. Schermata: build/rete-unica.png.
set -uo pipefail
cd "$(dirname "$0")/.."
disk=build/rete-unica.img
rm -f $disk && truncate -s 64M $disk
log=build/rete-unica.log
rm -f "$log" build/rete-unica-qmp.sock
timeout 600 qemu-system-x86_64 -snapshot -drive file=build/haikuos.img,format=raw,if=ide,index=0,media=disk \
  -drive file=$disk,format=raw,if=ide,index=1,media=disk,snapshot=off -m 512M -display none -no-reboot \
  -serial file:"$log" -qmp unix:build/rete-unica-qmp.sock,server,nowait -vga none \
  -device virtio-gpu-pci,id=vgpu,xres=1280,yres=800 \
  -netdev user,id=n0 -device rtl8139,netdev=n0 -netdev user,id=n1,net=10.0.3.0/24 -device pcnet,netdev=n1 \
  -netdev user,id=n2,net=10.0.4.0/24 -device igb,netdev=n2 >/dev/null 2>&1 &
pid=$!
for _ in $(seq 1 600); do grep -qF -e "[desk] scrivania pronta" -e "[PANIC]" "$log" 2>/dev/null && break; sleep 0.5; done
python3 - <<'P'
import json, socket, time
s = socket.socket(socket.AF_UNIX); s.connect("build/rete-unica-qmp.sock"); f = s.makefile("rw"); f.readline()
def cmd(c, a=None):
    f.write(json.dumps({"execute": c, **({"arguments": a} if a else {})}) + "\n"); f.flush()
    while "return" not in (r := json.loads(f.readline())) and "error" not in r: pass
def keys(*k): cmd("send-key", {"keys": [{"type": "qcode", "data": x} for x in k]}); time.sleep(0.5)
cmd("qmp_capabilities")
keys("ret"); time.sleep(3)
keys("meta_l")
for c in "impostazioni": keys(c)
keys("ret"); time.sleep(3)
keys("esc"); time.sleep(1)
for c in "rete": keys(c)
time.sleep(1)
keys("ret"); time.sleep(3)
cmd("screendump", {"filename": "build/rete-unica.ppm", "device": "vgpu"}); time.sleep(0.5)
P
kill $pid 2>/dev/null; wait $pid 2>/dev/null
python3 -c "from PIL import Image; Image.open('build/rete-unica.ppm').save('build/rete-unica.png')" 2>/dev/null
fail=0
for t in "[ok] rete unica: 3 schede insieme" "[ok] DHCP: ip 10.0.4.15 router 10.0.4.2 dns 10.0.4.3 (igb)"; do
  if grep -qF "$t" "$log"; then echo "OK    $t"; else echo "FALLITO $t"; fail=1; fi
done
if grep -qE "PANIC|ECCEZIONE|corazza chiusa" "$log"; then echo "FALLITO errore nel registro"; fail=1; fi
echo "schermata: build/rete-unica.png"
exit $fail
