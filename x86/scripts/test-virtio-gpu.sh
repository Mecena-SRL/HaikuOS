#!/usr/bin/env bash
# virtio-gpu in QEMU (docs/virtio-gpu.md). Richiede build/haikuos.img (scripts/build.sh).
# 1) VGA + virtio-gpu-pci: driver attivo, schermo sull'host, misure del flush, backend fusion;
# 2) solo VGA: ripiego su VBE; 3) solo virtio-gpu (niente VBE): schermo dal driver.
set -uo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"
fail=0

boot() { # $1 = log, $2 = riga di fine, $3 = file dello schermo virtio ("" = nessuno), resto = dispositivi
  local log=$1 done=$2 shot=$3; shift 3
  rm -f "$log" build/vgpu-qmp.sock
  timeout 150 qemu-system-x86_64 -snapshot -drive file=build/haikuos.img,format=raw,if=ide,index=0,media=disk \
    -m 128M -display none -no-reboot -serial file:"$log" -qmp unix:build/vgpu-qmp.sock,server,nowait "$@" >/dev/null 2>&1 &
  local pid=$!
  for _ in $(seq 1 280); do
    grep -qF -e "$done" -e "[PANIC]" -e "[ECCEZIONE]" "$log" 2>/dev/null && break
    sleep 0.5
  done
  sleep 1.5 # il desktop finisce il primo quadro
  if [ -n "$shot" ]; then
    python3 - "$shot" <<'P'
import json, socket, sys
s = socket.socket(socket.AF_UNIX); s.connect("build/vgpu-qmp.sock"); f = s.makefile("rw"); f.readline()
for c in ({"execute": "qmp_capabilities"}, {"execute": "screendump", "arguments": {"filename": sys.argv[1], "device": "vgpu"}}):
    f.write(json.dumps(c) + "\n"); f.flush(); f.readline()
P
  fi
  kill "$pid" 2>/dev/null; wait "$pid" 2>/dev/null
  grep -F -e "virtio" -e "gpu-virtio" -e "[profilo] flush" "$log"
}

check() { if grep -qF "$2" "$1"; then echo "OK    $2"; else echo "FALLITO $2"; fail=1; fi; }
absent() { if grep -qF "$2" "$1"; then echo "FALLITO presente: $2"; fail=1; else echo "OK    assente: $2"; fi; }

# Lo schermo virtio non è uniforme (c'è il desktop o la schermata di avvio).
shot_ok() {
  if python3 - "$1" <<'P'
import sys
d = open(sys.argv[1], "rb").read()
parts = d.split(b"\n", 3)
w, h = map(int, parts[1].split()); px = parts[3]
colors = {px[i:i + 3] for i in range(0, len(px), 3 * 97)}
print(f"schermo virtio {w}x{h}, {len(colors)} colori campionati")
sys.exit(0 if len(colors) > 4 else 1)
P
  then echo "OK    schermo virtio non vuoto"; else echo "FALLITO schermo virtio vuoto"; fail=1; fi
}

echo "--- 1: VGA + virtio-gpu-pci ---"
L=build/vgpu1.log
boot $L "con desktop" build/vgpu1.ppm -device VGA,vgamem_mb=64 -device virtio-gpu-pci,id=vgpu
check $L "[ok] virtio-gpu: schermo "
check $L "[ok] virtio-gpu: schermo legato al buffer di lavoro"
check $L "VBE resta di riserva"
check $L "[profilo] flush virtio-gpu "
check $L "[profilo] flush VBE "
check $L "[fusion] virtio-gpu sondato"
check $L "somma corretta"
check $L "[mk] gpu-virtio pronto"
absent $L ": errore"
shot_ok build/vgpu1.ppm

echo "--- 2: solo VGA (ripiego) ---"
L=build/vgpu2.log
boot $L "con desktop" "" -device VGA,vgamem_mb=64
check $L "[mk] gpu-virtio non attivo: schermo VBE"
check $L "[ok] framebuffer "
check $L "[mk] gpu-virtio fermo"
absent $L "[ok] virtio-gpu"

echo "--- 3: solo virtio-gpu-pci (niente VBE) ---"
L=build/vgpu3.log
boot $L "con desktop" build/vgpu3.ppm -vga none -device virtio-gpu-pci,id=vgpu
check $L "[ok] virtio-gpu: schermo legato al buffer di lavoro"
check $L "senza VBE"
shot_ok build/vgpu3.ppm
exit $fail
