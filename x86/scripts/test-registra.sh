#!/usr/bin/env bash
# Diapason registra dal microfono nel kernel, in QEMU: l'uscita della scheda finta (PulseAudio) è anche il suo microfono, quindi
# si registra il metronomo. Primo avvio: brano vuoto, una traccia di voce, R (build/registra-1*.png). Secondo avvio, stesso
# disco: la scrivania riapre il brano con la forma d'onda della sua registrazione (build/registra-2*.png). L'emulatore va a un quarto di un
# PC, e con meno di quattro processori non ce la fa: qui si guarda che i file restino, non come suonano.
set -uo pipefail
cd "$(dirname "$0")/.."
disk=build/registra.img pa=$(mktemp -d)
rm -f $disk && truncate -s 256M $disk
pulseaudio -n --daemonize=no --exit-idle-time=-1 --use-pid-file=no -L "module-null-sink sink_name=brano rate=48000" \
  -L "module-native-protocol-unix socket=$pa/s auth-anonymous=1" >build/registra-pa.log 2>&1 &
pulse=$!
for _ in $(seq 50); do [ -S "$pa/s" ] && break; sleep 0.1; done
boot() { # $1 = passo
  rm -f build/registra-qmp.sock build/registra-$1.log
  timeout 400 qemu-system-x86_64 -snapshot -drive file=build/haikuos.img,format=raw,if=ide,index=0,media=disk \
    -drive file=$disk,format=raw,if=ide,index=1,media=disk,snapshot=off -m 512M -smp 4 -display none -no-reboot \
    -serial file:build/registra-$1.log -qmp unix:build/registra-qmp.sock,server,nowait -vga none \
    -device virtio-gpu-pci,id=vgpu,xres=1440,yres=900 -rtc base=2026-12-14T21:00:00 \
    -audiodev pa,id=snd0,server=unix:$pa/s,out.name=brano,in.name=brano.monitor -device ich9-intel-hda -device hda-duplex,audiodev=snd0 >/dev/null 2>&1 &
  local pid=$!
  for _ in $(seq 1 400); do grep -qF -e "[desk] scrivania pronta" -e "[PANIC]" build/registra-$1.log 2>/dev/null && break; sleep 0.5; done
  python3 - "$1" <<'P'
import json, socket, sys, time
n = sys.argv[1]
s = socket.socket(socket.AF_UNIX); s.connect("build/registra-qmp.sock"); f = s.makefile("rw"); f.readline()
def cmd(c, a=None):
    f.write(json.dumps({"execute": c, **({"arguments": a} if a else {})}) + "\n"); f.flush()
    while "return" not in (r := json.loads(f.readline())) and "error" not in r: pass
def keys(*k): cmd("send-key", {"keys": [{"type": "qcode", "data": x} for x in k]}); time.sleep(0.4)
def write(t): [keys("spc" if c == " " else c) for c in t]
def shot(k): cmd("screendump", {"filename": f"build/registra-{n}{k}.ppm", "device": "vgpu"}); time.sleep(0.5)
cmd("qmp_capabilities")
keys("ret"); time.sleep(4)
if n == "1":
    keys("meta_l"); write("diapason"); keys("ret"); time.sleep(5)
    keys("ret"); time.sleep(4)
    keys("meta_l"); write("nuova traccia"); time.sleep(2); shot("a"); keys("ret"); time.sleep(2)
    keys("r"); time.sleep(25); shot("b")
    keys("spc"); time.sleep(6); shot("c")
    time.sleep(8)
else:
    time.sleep(6); shot("a"); keys("spc"); time.sleep(12); shot("b")
P
  kill $pid 2>/dev/null; wait $pid 2>/dev/null
  for f in build/registra-$1?.ppm; do python3 -c "import sys; from PIL import Image; Image.open(sys.argv[1]).save(sys.argv[2])" $f ${f%.ppm}.png; done
}
boot 1
boot 2
kill $pulse 2>/dev/null; rm -rf "$pa"
grep -aE "PANIC|guasto" build/registra-?.log && exit 1 || exit 0
