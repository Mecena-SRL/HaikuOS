#!/usr/bin/env bash
# Il lettore di schermo parla dall'AC97 (registrato in build/voce.wav): Super+Ctrl+Invio, Indice, Esc.
# Tre frasi e basta: prima la fine di ogni frase restava in coda e suonava all'inizio della frase dopo,
# dietro un secondo di silenzio inventato dalla scheda. Richiede build/haikuos.img.
# AUDIO=hda prova l'Intel HDA invece dell'AC97 (AUDIO=hda-ich9: controller ICH9).
set -uo pipefail
case "${AUDIO:-ac97}" in
  hda) card="-device intel-hda -device hda-output,audiodev=snd0" ;;
  hda-ich9) card="-device ich9-intel-hda -device hda-duplex,audiodev=snd0" ;;
  *) card="-device AC97,audiodev=snd0" ;;
esac
cd "$(dirname "$0")/.."
log=build/voce.log; wav=build/voce.wav; sock=build/voce-qmp.sock
rm -f $log $wav $sock
timeout 300 qemu-system-x86_64 -snapshot -drive file=build/haikuos.img,format=raw,if=ide,index=0,media=disk \
  -m 512M -display none -no-reboot -serial file:$log -qmp unix:$sock,server,nowait -vga none \
  -device virtio-gpu-pci,xres=1280,yres=800 -rtc base=2026-12-14T12:00:00 \
  -audiodev wav,id=snd0,path=$wav $card >/dev/null 2>&1 &
pid=$!
for _ in $(seq 1 600); do grep -qF -e "[desk] scrivania pronta" -e "[PANIC]" $log 2>/dev/null && break; sleep 0.5; done
python3 - $sock <<'P'
import json, socket, sys, time
s = socket.socket(socket.AF_UNIX); s.connect(sys.argv[1]); f = s.makefile("rw"); f.readline()
def cmd(c, a=None):
    f.write(json.dumps({"execute": c, **({"arguments": a} if a else {})}) + "\n"); f.flush()
    while "return" not in (r := json.loads(f.readline())) and "error" not in r: pass
def keys(*k): cmd("send-key", {"keys": [{"type": "qcode", "data": x} for x in k]}); time.sleep(6)
cmd("qmp_capabilities")
keys("ret"); keys("meta_l", "ctrl", "ret"); keys("meta_l"); keys("esc")
P
kill $pid 2>/dev/null; wait $pid 2>/dev/null
python3 - $wav <<'P'
import sys, wave
w = wave.open(sys.argv[1]); r = w.getframerate(); b = w.readframes(w.getnframes())
x = memoryview(b).cast("h")[:: w.getnchannels()]
# Pezzi di voce separati da almeno mezzo secondo di quiete.
loud = [max(map(abs, x[i:i + r // 20])) > 1000 for i in range(0, len(x) - r // 20, r // 20)]
n, quiet = 0, 99
for l in loud:
    n += l and quiet >= 10
    quiet = 0 if l else quiet + 1
print("frasi", n)
sys.exit(n != 3)
P
