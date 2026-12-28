#!/usr/bin/env bash
# Musica isolata: chiede «Musica», poi Album (build/musica-1.png), brani (2), un brano che suona (3), Video (4).
# Il suono esce dalla scheda (build/musica.wav): il brano, due secondi di pausa, di nuovo il brano. Poi un
# M4A (AAC) a 44,1 kHz aperto dalla ricerca: una nota a 1 kHz. Richiede KERNEL_FEATURES=audio-test.
set -uo pipefail
cd "$(dirname "$0")/.."
rm -f build/musica-qmp.sock build/musica.log
timeout 300 qemu-system-x86_64 -snapshot -drive file=build/haikuos.img,format=raw,if=ide,index=0,media=disk \
  -m 512M -display none -no-reboot -serial file:build/musica.log -qmp unix:build/musica-qmp.sock,server,nowait -vga none \
  -audiodev wav,id=snd,path=build/musica.wav,timer-period=1000 -device ich9-intel-hda -device hda-output,audiodev=snd \
  -device virtio-gpu-pci,id=vgpu,xres=1280,yres=800 -rtc base=2026-12-14T12:00:00 >/dev/null 2>&1 &
pid=$!
for _ in $(seq 1 600); do grep -qF -e "[desk] scrivania pronta" -e "[PANIC]" build/musica.log 2>/dev/null && break; sleep 0.5; done
python3 - <<'P'
import json, socket, time
s = socket.socket(socket.AF_UNIX); s.connect("build/musica-qmp.sock"); f = s.makefile("rw"); f.readline()
def cmd(c, a=None):
    f.write(json.dumps({"execute": c, **({"arguments": a} if a else {})}) + "\n"); f.flush()
    while "return" not in (r := json.loads(f.readline())) and "error" not in r: pass
def keys(*k): cmd("send-key", {"keys": [{"type": "qcode", "data": x} for x in k]}); time.sleep(0.3)
def shot(n): cmd("screendump", {"filename": f"build/musica-{n}.ppm", "device": "vgpu"})
cmd("qmp_capabilities")
keys("ret"); time.sleep(4)
keys("meta_l"); [keys(c) for c in "musica"]; keys("ret"); time.sleep(3)
shot(0); keys("ret"); time.sleep(3); shot(1)
keys("tab"); keys("tab"); time.sleep(2); shot(2)
keys("down"); keys("ret"); time.sleep(8); shot(3)
keys("spc"); time.sleep(2); keys("spc"); time.sleep(4)
keys("tab"); keys("ret"); time.sleep(3); shot(4)
keys("meta_l"); [keys(c) for c in "collaudo"]; keys("ret"); time.sleep(5); shot(5)
P
kill $pid 2>/dev/null; wait $pid 2>/dev/null
for n in 0 1 2 3 4 5; do python3 -c "import sys; from PIL import Image; Image.open(sys.argv[1]).save(sys.argv[2])" build/musica-$n.ppm build/musica-$n.png; done
grep -aE "PANIC" build/musica.log && exit 1
python3 - build/musica.wav <<'P'
import array, sys
b = open(sys.argv[1], "rb").read()
ch, hz = b[22], int.from_bytes(b[24:28], "little")
x = array.array("h", b[44 : 44 + (len(b) - 44) // 4 * 4])[::ch]
# Pezzi con suono, separati da almeno un secondo di silenzio. Quelli corti sono le note di collaudo all'avvio.
w = hz // 20
on = [max(map(abs, x[i : i + w])) > 60 for i in range(0, len(x) - w, w)]
runs, gap = [], 99
for i, v in enumerate(on):
    if v and gap >= 20: runs.append([i, i])
    if v: runs[-1][1] = i
    gap = 0 if v else gap + 1
print("suono:", ", ".join(f"da {a / 20:.1f} a {z / 20:.1f} s" for a, z in runs))
runs = [r for r in runs if r[1] - r[0] > 60]
if len(runs) != 3: sys.exit("i pezzi lunghi dovevano essere tre")
a, z = runs[-1]
seg = x[(a + 20) * w : (a + 60) * w]
f = sum(1 for p, q in zip(seg, seg[1:]) if p < 0 <= q) * hz / len(seg)
jump = max(abs(p - q) for p, q in zip(seg, seg[1:])) / max(seg)
print(f"M4A: {f:.1f} Hz, salto massimo {jump:.3f} del picco")
sys.exit(not (abs(f - 1000) < 5 and jump < 0.2))
P
[ $? = 0 ] && echo "[ok] Musica suona" || { echo "[ERRORE] Musica"; exit 1; }
