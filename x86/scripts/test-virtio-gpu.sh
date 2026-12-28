#!/usr/bin/env bash
# virtio-gpu in QEMU sulla scrivania vettoriale (docs/virtio-gpu.md). Richiede build/haikuos.img.
# 512 MB: serve l'heap grande della scrivania configurata. VGA con 16 MB: schermo fino a 1920x1200.
# 1) VGA + virtio-gpu-pci: driver attivo, misure, scrivania sull'host;
# 2) solo VGA: ripiego su VBE, stessa scrivania (confronto dei fotogrammi);
# 3) solo virtio-gpu (niente VBE): scrivania disegnata solo dal driver;
# 4) virtio-gpu con 3D virgl (Xvfb + Mesa nell'host), una seconda scheda e più core: prova di
#    conformità, calcolo vero sulla GPU, GPU e processore insieme sulla stessa immagine.
set -uo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"
fail=0
VGA=(-device VGA,vgamem_mb=16)

boot() { # $1 = log, $2 = schermata virtio ("" = nessuna), resto = dispositivi
  local log=$1 shot=$2; shift 2
  rm -f "$log" build/vgpu-qmp.sock
  timeout 400 qemu-system-x86_64 -snapshot -drive file=build/haikuos.img,format=raw,if=ide,index=0,media=disk \
    -m 512M -display none -no-reboot -serial file:"$log" -qmp unix:build/vgpu-qmp.sock,server,nowait "$@" >/dev/null 2>&1 &
  local pid=$!
  for _ in $(seq 1 600); do
    grep -qF -e "[ok] scrivania configurata" -e "[PANIC]" -e "[ECCEZIONE]" "$log" 2>/dev/null && break
    sleep 0.5
  done
  # Invio sblocca, F4 apre Applicazioni (animata), poi il puntatore si muove: fotogrammi veri.
  python3 - "$shot" "$log" <<'P'
import json, socket, sys, time
s = socket.socket(socket.AF_UNIX); s.connect("build/vgpu-qmp.sock"); f = s.makefile("rw"); f.readline()
def cmd(c, a=None):
    f.write(json.dumps({"execute": c, **({"arguments": a} if a else {})}) + "\n"); f.flush()
    while "return" not in (r := json.loads(f.readline())) and "error" not in r: pass
def frames(): return open(sys.argv[2], errors="ignore").read().count("[desk] fotogramma")
def wait(n, t):
    end = time.time() + t
    while frames() < n and time.time() < end: time.sleep(0.5)
cmd("qmp_capabilities")
for k in ("ret", "f4"):
    cmd("send-key", {"keys": [{"type": "qcode", "data": k}]}); time.sleep(4)
for i in range(400):
    cmd("input-send-event", {"events": [{"type": "rel", "data": {"axis": "x", "value": 6 if i % 80 < 40 else -6}}]})
    time.sleep(0.05)
wait(3, 120)
if sys.argv[1]:
    cmd("screendump", {"filename": sys.argv[1], "device": "vgpu"})
P
  kill "$pid" 2>/dev/null; wait "$pid" 2>/dev/null
  grep -F -e "virtio" -e "[mk] schermo" -e "[profilo] flush" -e "scrivania" -e "[desk]" "$log"
}

check() { if grep -qF "$2" "$1"; then echo "OK    $2"; else echo "FALLITO $2"; fail=1; fi; }
absent() { if grep -qF "$2" "$1"; then echo "FALLITO presente: $2"; fail=1; else echo "OK    assente: $2"; fi; }

# Media del flush per fotogramma della scrivania (righe "[desk] fotogramma N ms, flush M us").
desk_avg() {
  awk -v what="$2" '/\[desk\] fotogramma/ { n++; ms += $3; us += $6 }
    END { if (n) printf "MISURA %s: %d fotogrammi, disegno+flush %d ms, flush %d us (media)\n", what, n, ms / n, us / n; else print "FALLITO nessun fotogramma " what }' "$1"
  grep -qF "[desk] fotogramma" "$1" || fail=1
}

# Lo schermo virtio non è uniforme (c'è la scrivania).
shot_ok() {
  if python3 - "$1" <<'P'
import sys
d = open(sys.argv[1], "rb").read()
parts = d.split(b"\n", 3)
w, h = map(int, parts[1].split()); px = parts[3]
colors = {px[i:i + 3] for i in range(0, len(px), 3 * 97)}
print(f"schermo virtio {w}x{h}, {len(colors)} colori campionati")
sys.exit(0 if len(colors) > 50 else 1)
P
  then echo "OK    schermo virtio con la scrivania"; else echo "FALLITO schermo virtio vuoto"; fail=1; fi
}

echo "--- 1: VGA + virtio-gpu-pci ---"
L=build/vgpu1.log
boot $L build/vgpu1.ppm "${VGA[@]}" -device virtio-gpu-pci,id=vgpu
check $L "[ok] virtio-gpu: schermo legato al buffer di lavoro"
check $L "VBE resta di riserva"
check $L "[ok] processore: nessuno schermo, prova di conformità superata"
check $L "processore: uguale"
check $L "[desk] sfondo"
check $L "[profilo] flush virtio-gpu "
check $L "[profilo] flush VBE "
check $L "[mk] schermo pronto"
check $L "[ok] scrivania configurata"
absent $L ": errore"
desk_avg $L "virtio-gpu"
shot_ok build/vgpu1.ppm

echo "--- 2: solo VGA (ripiego) ---"
L=build/vgpu2.log
boot $L "" "${VGA[@]}"
check $L "[mk] nessuna scheda prende lo schermo: resta VBE"
check $L "[ok] scrivania configurata"
absent $L "[ok] virtio-gpu"
desk_avg $L "VBE"

echo "--- 3: solo virtio-gpu-pci (niente VBE) ---"
L=build/vgpu3.log
boot $L build/vgpu3.ppm -vga none -device virtio-gpu-pci,id=vgpu
check $L "senza VBE"
check $L "[ok] scrivania configurata"
absent $L ": errore"
desk_avg $L "solo virtio-gpu"
shot_ok build/vgpu3.ppm
echo "--- 4: virtio-gpu con 3D (virgl) ---"
L=build/vgpu4.log
if ! command -v Xvfb >/dev/null; then
  echo "FALLITO Xvfb mancante (apt-get install xvfb libgl1-mesa-dri libegl-mesa0)"; fail=1
else
  [ -n "${DISPLAY:-}" ] || pgrep -f "Xvfb :9" >/dev/null || { Xvfb :9 -screen 0 1920x1200x24 >/dev/null 2>&1 & sleep 1; }
  rm -f $L
  DISPLAY=${DISPLAY:-:9} timeout 120 qemu-system-x86_64 -smp 4 -snapshot -drive file=build/haikuos.img,format=raw,if=ide,index=0,media=disk \
    -m 512M -display gtk,gl=on -no-reboot -serial file:$L "${VGA[@]}" -device virtio-gpu-gl-pci -device virtio-gpu-pci >/dev/null 2>&1 &
  pid=$!
  # Fino al primo fotogramma della scrivania: lo sfondo lo calcola la GPU.
  for _ in $(seq 1 400); do grep -qF -e "[desk] sfondo" -e "[PANIC]" $L 2>/dev/null && break; sleep 0.5; done
  kill $pid 2>/dev/null; wait $pid 2>/dev/null
  grep -F -e "virtio-gpu" -e "[gpu]" -e "processore" -e "[desk] sfondo" -e "schede e memoria" $L
  check $L "[ok] virtio-gpu: schermo 640x480, senza calcolo"
  check $L "[gpu] sfondo 160x100, virtio-gpu 3D: uguale"
  check $L "[gpu] sfondo 160x100, metà virtio-gpu 3D e metà processore: uguale"
  check $L "calcolato da virtio-gpu 3D"
  check $L "[gpu] scrivania, virtio-gpu 3D: stessi pixel"
  check $L "[ok] schede e memoria unificata, con memoria propria"
  absent $L "DIVERSI"
  absent $L "conformità fallita"
  absent $L "DIVERSO"
  absent $L ": errore"
fi
exit $fail
