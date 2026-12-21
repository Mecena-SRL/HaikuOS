#!/usr/bin/env bash
# Cache dei disegni su disco (docs/render-cache.md) e profilo PSP. Richiede build/haikuos.img.
# Per ogni profilo due avvii sullo stesso disco Kintsugi nuovo: il primo genera i disegni e li
# salva, il secondo li ricarica. In ogni avvio: sblocco, giro delle app (F12: apertura e
# riapertura), schermate.
# - pc:  1280x800, solo virtio-gpu, CPU alla velocità di QEMU (TCG);
# - psp: 480x272, solo virtio-gpu, CPU fissata a 250 milioni di istruzioni al secondo
#        (-icount shift=2): circa una CPU da 333 MHz come quella della PSP. Da verificare.
set -uo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"
fail=0
check() { if grep -qF "$2" "$1"; then echo "OK    $2"; else echo "FALLITO $2"; fail=1; fi; }
absent() { if grep -qF "$2" "$1"; then echo "FALLITO presente: $2"; fail=1; else echo "OK    assente: $2"; fi; }

run() { # $1 = nome, $2 = disco, $3 = prefisso schermate, resto = opzioni di QEMU
  local log=build/$1.log disk=$2 shot=$3; shift 3
  rm -f "$log" build/cache-qmp.sock
  timeout 1500 qemu-system-x86_64 -snapshot -drive file=build/haikuos.img,format=raw,if=ide,index=0,media=disk \
    -drive file="$disk",format=raw,if=ide,index=1,media=disk,snapshot=off \
    -m 512M -display none -no-reboot -serial file:"$log" -qmp unix:build/cache-qmp.sock,server,nowait -vga none "$@" >/dev/null 2>&1 &
  local pid=$!
  for _ in $(seq 1 2400); do
    grep -qF -e "[desk] scrivania pronta" -e "[PANIC]" -e "[ECCEZIONE]" "$log" 2>/dev/null && break
    sleep 0.5
  done
  python3 - "$log" "$shot" <<'P'
import json, socket, sys, time
log, shot = sys.argv[1], sys.argv[2]
s = socket.socket(socket.AF_UNIX); s.connect("build/cache-qmp.sock"); f = s.makefile("rw"); f.readline()
def cmd(c, a=None):
    f.write(json.dumps({"execute": c, **({"arguments": a} if a else {})}) + "\n"); f.flush()
    while "return" not in (r := json.loads(f.readline())) and "error" not in r: pass
def text(): return open(log, errors="ignore").read()
def until(s, t):
    end = time.time() + t
    while s not in text() and time.time() < end: time.sleep(0.1)
    return s in text()
def key(k): cmd("send-key", {"keys": [{"type": "qcode", "data": k}]})
def move(n):
    for i in range(n):
        cmd("input-send-event", {"events": [{"type": "rel", "data": {"axis": "x", "value": 4 if i % 40 < 20 else -4}}]})
        time.sleep(0.05)
cmd("qmp_capabilities")
key("ret")
time.sleep(3)
move(40)
if shot: cmd("screendump", {"filename": shot + "-scrivania.ppm", "device": "vgpu"})
key("f12")
if until("[giro] Foto: apertura", 900) and shot:
    cmd("screendump", {"filename": shot + "-foto.ppm", "device": "vgpu"})
until("[giro] totale riapertura", 900)
# Primo avvio: il puntatore fa disegnare la scrivania e la cache si salva (al massimo ogni 5 s).
end = time.time() + (240 if "[cache] vuota" in text() else 0)
while text().count("[cache] salvati") < 2 and time.time() < end:
    move(20)
time.sleep(1)
P
  kill "$pid" 2>/dev/null; wait "$pid" 2>/dev/null
  grep -F -e "[desk] scrivania pronta" -e "[desk] sfondo" -e "[cache]" -e "[giro]" "$log"
  grep -F -m 2 "[desk] fotogramma" "$log"
}

for prof in pc psp; do
  if [ $prof = pc ]; then
    OPT=(-device virtio-gpu-pci,id=vgpu,xres=1280,yres=800)
  else
    OPT=(-device virtio-gpu-pci,id=vgpu,xres=480,yres=272 -icount shift=2,sleep=on)
  fi
  disk=build/cache-$prof.img
  rm -f $disk && truncate -s 64M $disk
  echo "--- $prof: primo avvio (disco nuovo) ---"
  run cache-$prof-1 $disk build/$prof-1 "${OPT[@]}"
  L=build/cache-$prof-1.log
  check $L "[cache] vuota: primo avvio"
  check $L "[desk] scrivania pronta"
  check $L "[giro] totale riapertura"
  check $L "[cache] salvati"
  echo "--- $prof: riavvio (disegni nella cache) ---"
  run cache-$prof-2 $disk build/$prof-2 "${OPT[@]}"
  L=build/cache-$prof-2.log
  check $L "disegni ricaricati dal disco"
  check $L "[giro] totale riapertura"
  absent $L "[desk] sfondo"
  for l in build/cache-$prof-*.log; do absent $l "[PANIC]"; done
done
for p in build/pc-1-*.ppm build/psp-1-*.ppm; do
  [ -f "$p" ] && python3 -c "import sys; from PIL import Image; Image.open(sys.argv[1]).save(sys.argv[1][:-4] + '.png')" "$p" 2>/dev/null
done
exit $fail
