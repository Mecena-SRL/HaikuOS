#!/usr/bin/env bash
# La scrivania fuori dal kernel: compila il programma e il kernel di prova, avvia in QEMU e fotografa
# (build/scrivania-0.png all'avvio, -1 col Terminale, -2 con una nota in Appunti salvata sul disco). Lascia il kernel di prova in build/: rifare build.sh.
set -uo pipefail
cd "$(dirname "$0")/.."
(cd ../apps/scrivania && RUSTC_BOOTSTRAP=1 cargo build -q --release) || exit 1
KERNEL_FEATURES=scrivania-fuori scripts/build.sh >/dev/null 2>&1 || exit 1
rm -f build/scrivania-qmp.sock build/scrivania.log
rm -f build/scrivania-dati.img; truncate -s 64M build/scrivania-dati.img
timeout 300 qemu-system-x86_64 -snapshot -drive file=build/haikuos.img,format=raw,if=ide,index=0,media=disk -drive file=build/scrivania-dati.img,format=raw,if=ide,index=1,media=disk \
  -m 512M -display none -no-reboot -serial file:build/scrivania.log -qmp unix:build/scrivania-qmp.sock,server,nowait -vga none \
  -device virtio-gpu-pci,id=vgpu,xres=1280,yres=800 -rtc base=2026-12-14T12:00:00 \
  -fw_cfg name=opt/prova/scrivania,file=../apps/scrivania/target/x86_64-scrivania/release/scrivania >/dev/null 2>&1 &
pid=$!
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
key("meta_l"); time.sleep(2); [key(c) for c in "terminale"]; key("ret"); time.sleep(4); [key(c) for c in "ls"]; key("ret"); time.sleep(3); shot(1)
key("meta_l"); time.sleep(2); [key(c) for c in "appunti"]; key("ret"); time.sleep(3); [key(c) for c in "ciao"]; time.sleep(6); shot(2)
P
kill $pid 2>/dev/null; wait $pid 2>/dev/null
for n in 0 1 2; do python3 -c "import sys; from PIL import Image; Image.open(sys.argv[1]).save(sys.argv[2])" build/scrivania-$n.ppm build/scrivania-$n.png; done
grep -a -E "scrivania|PANIC|app fermata|ECCEZIONE" build/scrivania.log
grep -aqF "[scrivania] salvato" build/scrivania.log && ! grep -aqF "non salvato" build/scrivania.log
