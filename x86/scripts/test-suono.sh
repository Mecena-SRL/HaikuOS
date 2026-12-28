#!/usr/bin/env bash
# Impostazioni › Suono (docs/audio.md §2 quinquies), con due schede: mentre Musica suona sulla prima si sceglie la
# seconda (build/suono-1.png) e il suono ci passa; al secondo avvio, sullo stesso disco, è ancora la seconda
# (build/suono-2.png). Richiede build/haikuos.img.
set -uo pipefail
cd "$(dirname "$0")/.."
disk=build/suono.img
rm -f $disk && truncate -s 64M $disk
boot() { # $1 = quale avvio
  rm -f build/suono-$1.log build/suono-qmp.sock
  timeout 300 qemu-system-x86_64 -snapshot -drive file=build/haikuos.img,format=raw,if=ide,index=0,media=disk \
    -drive file=$disk,format=raw,if=ide,index=1,media=disk,snapshot=off -m 512M -display none -no-reboot \
    -serial file:build/suono-$1.log -qmp unix:build/suono-qmp.sock,server,nowait -vga none \
    -audiodev wav,id=a,path=build/suono-$1a.wav -device ich9-intel-hda -device hda-output,audiodev=a \
    -audiodev wav,id=b,path=build/suono-$1b.wav -device AC97,audiodev=b \
    -device virtio-gpu-pci,id=vgpu,xres=1280,yres=800 -rtc base=2026-12-14T12:00:00 >/dev/null 2>&1 &
  local pid=$!
  for _ in $(seq 1 600); do grep -qF -e "[desk] scrivania pronta" -e "[PANIC]" build/suono-$1.log 2>/dev/null && break; sleep 0.5; done
  python3 - "$1" <<'P'
import json, socket, sys, time
s = socket.socket(socket.AF_UNIX); s.connect("build/suono-qmp.sock"); f = s.makefile("rw"); f.readline()
def cmd(c, a=None):
    f.write(json.dumps({"execute": c, **({"arguments": a} if a else {})}) + "\n"); f.flush()
    while "return" not in (r := json.loads(f.readline())) and "error" not in r: pass
def keys(*k): cmd("send-key", {"keys": [{"type": "qcode", "data": x} for x in k]}); time.sleep(0.3)
def cerca(t): keys("meta_l"); [keys(c) for c in t]; keys("ret"); time.sleep(3)
cmd("qmp_capabilities")
keys("ret"); time.sleep(4)
cerca("musica"); keys("ret"); time.sleep(3); keys("tab"); keys("tab"); time.sleep(2); keys("down"); keys("ret"); time.sleep(5)
cerca("suono")
if sys.argv[1] == "1": [keys("down") for _ in range(4)]; keys("ret"); time.sleep(5)
cmd("screendump", {"filename": f"build/suono-{sys.argv[1]}.ppm", "device": "vgpu"})
P
  kill $pid 2>/dev/null; wait $pid 2>/dev/null
  python3 -c "import sys; from PIL import Image; Image.open(sys.argv[1]).save(sys.argv[2])" build/suono-$1.ppm build/suono-$1.png
}
boot 1; boot 2
grep -aE "PANIC" build/suono-?.log && exit 1
python3 - <<'P'
import array, sys
def secondi(n):
    b = open(f"build/suono-{n}.wav", "rb").read()
    x, w = array.array("h", b[44 : 44 + (len(b) - 44) // 4 * 4]), int.from_bytes(b[24:28], "little") // 5
    return sum(max(map(abs, x[i : i + w])) > 60 for i in range(0, len(x) - w, w)) / 10
t = {n: secondi(n) for n in ("1a", "1b", "2a", "2b")}
print("secondi di suono:", t)
sys.exit(not (t["1a"] > 3 and t["1b"] > 3 and t["2a"] == 0 and t["2b"] > 3))
P
[ $? = 0 ] && echo "[ok] il suono va dove si è scelto" || { echo "[ERRORE] scelta dell'uscita"; exit 1; }
