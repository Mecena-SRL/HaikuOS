#!/usr/bin/env bash
# La scrivania fuori dal kernel: compila il programma e il kernel di prova, avvia in QEMU e fotografa
# (build/scrivania-0.png all'avvio, -1 col Terminale, -2 con una nota in Appunti salvata sul disco, -3 con il Browser su una pagina presa dalla rete, -4 con la Calcolatrice isolata, -5 le Impostazioni di rete). Lascia il kernel di prova in build/: rifare build.sh.
set -uo pipefail
cd "$(dirname "$0")/.."
(cd ../apps/scrivania && RUSTC_BOOTSTRAP=1 cargo build -q --release) || exit 1
KERNEL_FEATURES=scrivania-fuori scripts/build.sh >/dev/null 2>&1 || exit 1
rm -f build/scrivania-qmp.sock build/scrivania.log
rm -f build/scrivania-dati.img; truncate -s 64M build/scrivania-dati.img
timeout 300 qemu-system-x86_64 -snapshot -drive file=build/haikuos.img,format=raw,if=ide,index=0,media=disk -drive file=build/scrivania-dati.img,format=raw,if=ide,index=1,media=disk \
  -m 512M -display none -no-reboot -serial file:build/scrivania.log -qmp unix:build/scrivania-qmp.sock,server,nowait -vga none \
  -netdev user,id=n0 -device virtio-net-pci,netdev=n0 -device virtio-gpu-pci,id=vgpu,xres=1280,yres=800 -rtc base=2026-12-14T12:00:00 \
  -fw_cfg name=opt/prova/scrivania,file=../apps/scrivania/target/x86_64-scrivania/release/scrivania >/dev/null 2>&1 &
pid=$!
mkdir -p build/scrivania-web && echo "<h1>ciao dalla rete</h1>" > build/scrivania-web/index.html
python3 -m http.server 8098 --bind 127.0.0.1 --directory build/scrivania-web > build/scrivania-web.log 2>&1 &
web=$!
for _ in $(seq 1 400); do grep -aqF -e "[scrivania] primo fotogramma" -e "PANIC" -e "[ERRORE] scrivania" -e "panico" build/scrivania.log 2>/dev/null && break; sleep 0.5; done
python3 - <<'P'
import json, socket, time
s = socket.socket(socket.AF_UNIX); s.connect("build/scrivania-qmp.sock"); f = s.makefile("rw"); f.readline()
def cmd(c, a=None):
    f.write(json.dumps({"execute": c, **({"arguments": a} if a else {})}) + "\n"); f.flush()
    while "return" not in (r := json.loads(f.readline())) and "error" not in r: pass
def shot(n): cmd("screendump", {"filename": f"build/scrivania-{n}.ppm", "device": "vgpu"})
cmd("qmp_capabilities"); time.sleep(3); shot(0)
def key(k): cmd("send-key", {"keys": [{"type": "qcode", "data": k}]}); time.sleep(0.4)
key("meta_l"); time.sleep(2); [key(c) for c in "terminale"]; key("ret"); time.sleep(4); [key(c) for c in "ls"]; key("ret"); time.sleep(3)
# Un file nuovo in casa: la custodia lo porta sul disco.
[key(c) for c in "touch"]; key("spc"); [key(c) for c in "nota"]; key("ret"); time.sleep(4); [key(c) for c in "ls"]; key("ret"); time.sleep(3); shot(1)
key("meta_l"); time.sleep(2); [key(c) for c in "appunti"]; key("ret"); time.sleep(3); [key(c) for c in "ciao"]; time.sleep(6); shot(2)
key("meta_l"); time.sleep(2); [key(c) for c in "browser"]; key("ret"); time.sleep(4)
def keys(*k): cmd("send-key", {"keys": [{"type": "qcode", "data": x} for x in k]}); time.sleep(0.4)
# http://10.0.2.2:8098 (layout italiano: ':' = maiusc+punto, '/' = maiusc+7)
for c in "http://10.0.2.2:8098":
    keys(*{":": ("shift", "dot"), "/": ("shift", "7"), ".": ("dot",)}.get(c, (c,)))
key("ret"); time.sleep(6); shot(3)
# La Calcolatrice è un'app isolata: la esegue il kernel.
key("meta_l"); time.sleep(2); [key(c) for c in "calcolatrice"]; key("ret"); time.sleep(5); [key(c) for c in "12"]; time.sleep(3); shot(4)
# Impostazioni, Rete: le schede le dice il kernel.
key("meta_l"); time.sleep(2); [key(c) for c in "impostazioni"]; key("ret"); time.sleep(4); key("esc"); time.sleep(2); [key(c) for c in "rete"]; key("ret"); time.sleep(4); shot(5)
time.sleep(2)
# Spegnimento dal menu: prima salva i tavoli.
key("meta_l"); time.sleep(2); [key(c) for c in "spegni"]; key("ret"); time.sleep(8)
P
kill -0 $pid 2>/dev/null && spento=no || spento=si
echo "spento dal menu: $spento"
kill $pid $web 2>/dev/null; wait $pid $web 2>/dev/null
for n in 0 1 2 3 4 5; do python3 -c "import sys; from PIL import Image; Image.open(sys.argv[1]).save(sys.argv[2])" build/scrivania-$n.ppm build/scrivania-$n.png; done
grep -a -E "scrivania|\[iso\]|PANIC|app fermata|ECCEZIONE" build/scrivania.log
grep -aqF "[scrivania] salvato" build/scrivania.log && grep -aqF "[iso] Calcolatrice:" build/scrivania.log && [ $spento = si ] && grep -aqF "[casa] salvato nota" build/scrivania.log && grep -aqF "scrivo casa:/Library/Tables" build/scrivania.log && ! grep -aqF "NON salvato" build/scrivania.log && ! grep -aqF "non salvato" build/scrivania.log && grep -q "GET / HTTP/1.1. 200" build/scrivania-web.log
