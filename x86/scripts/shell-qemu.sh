#!/usr/bin/env bash
# Terminale nel kernel vero: apre la scrivania in QEMU, scrive le righe date e fotografa la fine.
# Uso: shell-qemu.sh NOME 'riga 1' 'riga 2' ...  →  build/shell-NOME.png e build/shell-NOME.log
set -uo pipefail
cd "$(dirname "$0")/.."
n=$1; shift
disk=build/shell-$n.img; rm -f "$disk" build/shell-$n.sock build/shell-$n.log; truncate -s 64M "$disk"
timeout 300 qemu-system-x86_64 -snapshot -drive file=build/haikuos.img,format=raw,if=ide,index=0,media=disk \
  -drive file="$disk",format=raw,if=ide,index=1,media=disk -m 512M -display none -no-reboot \
  -serial file:build/shell-$n.log -qmp unix:build/shell-$n.sock,server,nowait -vga none \
  -device virtio-gpu-pci,id=vgpu,xres=1280,yres=800 -rtc base=2026-12-14T12:00:00 >/dev/null 2>&1 &
pid=$!
for _ in $(seq 1 500); do grep -qF -e "[desk] scrivania pronta" -e "[PANIC]" build/shell-$n.log 2>/dev/null && break; sleep 0.5; done
python3 - "$n" "$@" <<'P'
import json, socket, sys, time
n, lines = sys.argv[1], sys.argv[2:]
s = socket.socket(socket.AF_UNIX); s.connect(f"build/shell-{n}.sock"); f = s.makefile("rw"); f.readline()
def cmd(c, a=None):
    f.write(json.dumps({"execute": c, **({"arguments": a} if a else {})}) + "\n"); f.flush()
    while "return" not in (r := json.loads(f.readline())) and "error" not in r: pass
def keys(*k): cmd("send-key", {"keys": [{"type": "qcode", "data": x} for x in k], "hold-time": 40}); time.sleep(0.12)
# Tastiera italiana.
IT = {" ": "spc", "-": "slash", ".": "dot", ",": "comma", "'": "minus", "+": "bracket_right", "\\": "grave_accent", "<": "less",
      "|": "shift grave_accent", ">": "shift less", "*": "shift bracket_right", "&": "shift 6", '"': "shift 2", "$": "shift 4",
      "/": "shift 7", "(": "shift 8", ")": "shift 9", "=": "shift 0", ";": "shift comma", ":": "shift dot", "_": "shift slash", "?": "shift minus", "!": "shift 1", "%": "shift 5"}
def write(t):
    for c in t: keys(*IT.get(c, f"shift {c.lower()}" if c.isupper() else c).split())
cmd("qmp_capabilities")
keys("ret"); time.sleep(4)
keys("meta_l"); write("terminale"); keys("ret"); time.sleep(3)
for l in lines: write(l); keys("ret"); time.sleep(1.5)
time.sleep(1)
cmd("screendump", {"filename": f"build/shell-{n}.ppm", "device": "vgpu"})
P
kill $pid 2>/dev/null; wait $pid 2>/dev/null
python3 -c "import sys; from PIL import Image; Image.open(sys.argv[1]).save(sys.argv[2])" build/shell-$n.ppm build/shell-$n.png
rm -f "$disk" build/shell-$n.ppm
grep -E "PANIC|ECCEZIONE" build/shell-$n.log; true
