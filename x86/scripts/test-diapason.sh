#!/usr/bin/env bash
# Diapason nel kernel, in QEMU con una scheda Intel HDA: «Comincia da», il brano «Vento di mare», una
# strumentale di qualche secondo che finisce in build/diapason.wav, un pezzo spostato, tre tamburi dal vivo. Immagini in
# build/diapason-*.png. L'emulatore calcola molto più piano di un PC: qui i buchi nel suono dicono
# quanto pesa il motore, non come suonerà una macchina vera.
set -uo pipefail
cd "$(dirname "$0")/.."
rm -f build/dia-qmp.sock build/diapason.{log,wav}
timeout 300 qemu-system-x86_64 -snapshot -drive file=build/haikuos.img,format=raw,if=ide,index=0,media=disk \
  -m 512M -smp 2 -display none -no-reboot -serial file:build/diapason.log -qmp unix:build/dia-qmp.sock,server,nowait -vga none \
  -device virtio-gpu-pci,id=vgpu,xres=1440,yres=900 -rtc base=2026-12-14T${ORA:-21}:00:00 \
  -audiodev wav,id=snd0,path=build/diapason.wav,timer-period=1000 -device ich9-intel-hda -device hda-output,audiodev=snd0 >/dev/null 2>&1 &
pid=$!
for _ in $(seq 1 400); do grep -qF -e "[desk] scrivania pronta" -e "[PANIC]" build/diapason.log 2>/dev/null && break; sleep 0.5; done
python3 - <<'P'
import json, socket, time
s = socket.socket(socket.AF_UNIX); s.connect("build/dia-qmp.sock"); f = s.makefile("rw"); f.readline()
def cmd(c, a=None):
    f.write(json.dumps({"execute": c, **({"arguments": a} if a else {})}) + "\n"); f.flush()
    while "return" not in (r := json.loads(f.readline())) and "error" not in r: pass
def keys(*k): cmd("send-key", {"keys": [{"type": "qcode", "data": x} for x in k]}); time.sleep(0.4)
def shot(n): cmd("screendump", {"filename": f"build/diapason-{n}.ppm", "device": "vgpu"})
cmd("qmp_capabilities")
keys("ret"); time.sleep(4)
keys("meta_l"); [keys(c) for c in "diapason"]; keys("ret"); time.sleep(5); shot(0)
keys("right"); keys("ret"); time.sleep(3); shot(1)
[keys("right") for _ in range(12)]; keys("spc"); time.sleep(15); shot(2)
keys("spc"); keys("ctrl", "a"); time.sleep(1); shot(3)
# Dal vivo, coi tasti del computer: cassa, charleston e ride, giù per due secondi.
def tieni(giu, *k): cmd("input-send-event", {"events": [{"type": "key", "data": {"down": giu, "key": {"type": "qcode", "data": x}}} for x in k]})
time.sleep(3); keys("ctrl", "k"); time.sleep(4)
tieni(True, "a", "d", "g"); time.sleep(2); shot(4); tieni(False, "a", "d", "g"); time.sleep(3); shot(5)
P
kill $pid 2>/dev/null; wait $pid 2>/dev/null
for n in 0 1 2 3 4 5; do python3 -c "import sys; from PIL import Image; Image.open(sys.argv[1]).save(sys.argv[2])" build/diapason-$n.ppm build/diapason-$n.png; done
python3 - <<'P'
import array
b = open("build/diapason.wav", "rb").read()
ch, hz = b[22], int.from_bytes(b[24:28], "little")
x = array.array("h", b[44 : 44 + (len(b) - 44) // 4 * 4])[::ch]
on = [i for i, v in enumerate(x) if abs(v) > 30]
if not on: raise SystemExit("[ERRORE] silenzio")
x = x[on[0] : on[-1]]; vuoti = [i for i in range(0, len(x) - 480, 480) if not any(x[i : i + 480])]
# Il suono dal vivo viene dopo almeno due secondi di silenzio.
zitto = max((i for i in range(0, len(x) - 2 * hz, hz // 10) if not any(x[i : i + 2 * hz])), default=0) + 2 * hz
print("[ok]" if any(abs(v) > 300 for v in x[zitto:]) and zitto > 2 * hz else "[ERRORE]", f"dal vivo: {(len(x) - zitto) / hz:.1f} s, picco {max(map(abs, x[zitto:]), default=0) / 32768:.2f}")
print(f"[ok] {len(x) / hz:.1f} s di suono, picco {max(map(abs, x)) / 32768:.2f}, vuoti {len(vuoti)} centesimi")
P
grep -aE "PANIC|guasto" build/diapason.log && exit 1 || exit 0
