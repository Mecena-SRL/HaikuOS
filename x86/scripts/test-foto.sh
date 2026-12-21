#!/usr/bin/env bash
# Foto isolata (per la prova collegare in desk.rs `AppKind::Photos if apps::iso::ready() => Iso::new(10)` prima di `AppKind::Photos => {`): chiede «Immagini», poi galleria per mese (build/foto-1.png) e visore (build/foto-2.png), ritocchi (build/foto-3.png), Nascoste (build/foto-4.png), Video (5), ricerca (6), preferito e Proprietà (7), Cestino (8), Ricordi (9), presentazione (10), Album (11, 12).
set -uo pipefail
cd "$(dirname "$0")/.."
rm -f build/foto-qmp.sock build/foto.log
timeout 300 qemu-system-x86_64 -snapshot -drive file=build/haikuos.img,format=raw,if=ide,index=0,media=disk \
  -m 512M -display none -no-reboot -serial file:build/foto.log -qmp unix:build/foto-qmp.sock,server,nowait -vga none \
  -device virtio-gpu-pci,id=vgpu,xres=1280,yres=800 -rtc base=2026-12-14T12:00:00 >/dev/null 2>&1 &
pid=$!
for _ in $(seq 1 600); do grep -qF -e "[desk] scrivania pronta" -e "[PANIC]" build/foto.log 2>/dev/null && break; sleep 0.5; done
python3 - <<'P'
import json, socket, time
s = socket.socket(socket.AF_UNIX); s.connect("build/foto-qmp.sock"); f = s.makefile("rw"); f.readline()
def cmd(c, a=None):
    f.write(json.dumps({"execute": c, **({"arguments": a} if a else {})}) + "\n"); f.flush()
    while "return" not in (r := json.loads(f.readline())) and "error" not in r: pass
def keys(*k): cmd("send-key", {"keys": [{"type": "qcode", "data": x} for x in k]}); time.sleep(0.3)
def shot(n): cmd("screendump", {"filename": f"build/foto-{n}.ppm", "device": "vgpu"})
cmd("qmp_capabilities")
keys("ret"); time.sleep(4)
keys("meta_l"); [keys(c) for c in "foto"]; keys("ret"); time.sleep(3)
shot(0); keys("ret"); time.sleep(3)
keys("right"); [keys("down") for _ in range(4)]; time.sleep(1); shot(1)
keys("ret"); time.sleep(2); shot(2)
keys("e"); keys("right"); keys("right"); keys("down"); keys("down"); keys("down"); keys("down"); keys("right"); time.sleep(2); shot(3)
keys("esc"); keys("h"); keys("esc"); keys("tab"); keys("tab"); keys("tab"); time.sleep(3); shot(4)
keys("tab"); keys("tab"); time.sleep(2); shot(5)
[keys(c) for c in "dolo"]; time.sleep(2); shot(6)
keys("esc"); keys("esc"); keys("tab"); keys("tab"); keys("tab"); keys("tab"); keys("tab"); keys("tab"); keys("tab"); keys("tab"); keys("tab")
keys("ret"); keys("f"); keys("i"); time.sleep(2); shot(7)
keys("delete"); time.sleep(2); shot(8)
keys("esc"); keys("esc"); [keys("tab") for _ in range(8)]; time.sleep(2); shot(9)
keys("ret"); keys("p"); time.sleep(4); shot(10)
keys("esc"); keys("esc"); keys("alt", "2"); time.sleep(2); shot(11)
keys("ret"); time.sleep(2); shot(12)
P
kill $pid 2>/dev/null; wait $pid 2>/dev/null
for n in $(seq 0 12); do python3 -c "import sys; from PIL import Image; Image.open(sys.argv[1]).save(sys.argv[2])" build/foto-$n.ppm build/foto-$n.png; done
grep -E "PANIC|guasto" build/foto.log
