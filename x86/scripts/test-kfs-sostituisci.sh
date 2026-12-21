#!/usr/bin/env bash
# Sostituzione di un disco guasto dall'app Dischi (docs/kintsugi.md), col kernel vero in QEMU:
# un pool a specchio parte con un disco solo, dalla scrivania il disco nuovo prende il posto di
# quello che manca, poi il sistema riparte col solo disco nuovo. Richiede build/haikuos.img.
# Schermate: build/sost-*.png (servono Pillow per il PNG).
set -uo pipefail
cd "$(dirname "$0")/.."
(cd ../apps/disks && cargo run -q --release --example specchio -- ../../x86/build) 2>/dev/null || { echo "FALLITO immagini"; exit 1; }
fail=0
check() { if grep -aqF "$2" "$1"; then echo "OK    $2"; else echo "FALLITO $2"; fail=1; fi; }
absent() { if grep -aqF "$2" "$1"; then echo "FALLITO presente: $2"; fail=1; else echo "OK    assente: $2"; fi; }
sock=build/sost.sock
boot() { # $1 = registro, poi i dischi
  local log=$1; shift
  rm -f "$log" $sock
  timeout 300 qemu-system-x86_64 -snapshot -drive file=build/sost-ide.img,format=raw,if=ide,index=0,media=disk \
    -device ahci,id=ahci0 "$@" -m 512M -display none -no-reboot -serial file:"$log" \
    -qmp unix:$sock,server,nowait -vga none -device virtio-gpu-pci,id=vgpu,xres=1280,yres=800 >build/sost-qemu.txt 2>&1 &
  pid=$!
  for _ in $(seq 1 240); do grep -qF -e "[desk] scrivania pronta" -e "[PANIC]" "$log" 2>/dev/null && break; sleep 0.5; done
}
cp build/haikuos.img build/sost-ide.img # copia: può girare insieme a test-qemu.sh
nuovo=(-drive file=build/spec-nuovo.img,format=raw,if=none,id=s0,snapshot=off -device ide-hd,drive=s0,bus=ahci0.0)
echo "--- avvio 1: manca il disco 1, si sostituisce ---"
boot build/sost1.log -drive file=build/spec-b.img,format=raw,if=ide,index=1,media=disk,snapshot=off "${nuovo[@]}"
python3 - $sock <<'P'
import json, socket, sys, time
s = socket.socket(socket.AF_UNIX); s.connect(sys.argv[1]); f = s.makefile("rw"); f.readline()
def cmd(c, a=None):
    f.write(json.dumps({"execute": c, **({"arguments": a} if a else {})}) + "\n"); f.flush()
    while "return" not in (r := json.loads(f.readline())) and "error" not in r: pass
def key(k): cmd("send-key", {"keys": [{"type": "qcode", "data": k}]}); time.sleep(0.4)
pos = [640, 400]
def click(x, y):
    dx, dy = x - pos[0], y - pos[1]; pos[:] = [x, y]
    while dx or dy:
        sx, sy = max(-20, min(20, dx)), max(-20, min(20, dy))
        cmd("input-send-event", {"events": [{"type": "rel", "data": {"axis": a, "value": v}} for a, v in (("x", sx), ("y", sy)) if v]})
        time.sleep(0.05); dx -= sx; dy -= sy
    time.sleep(0.4)
    for down in (True, False):
        cmd("input-send-event", {"events": [{"type": "btn", "data": {"button": "left", "down": down}}]}); time.sleep(0.3)
    time.sleep(1)
def shot(n):
    cmd("screendump", {"filename": f"build/sost-{n}.ppm", "device": "vgpu"}); time.sleep(0.5)
    try:
        from PIL import Image; Image.open(f"build/sost-{n}.ppm").save(f"build/sost-{n}.png")
    except ImportError: pass
cmd("qmp_capabilities")
key("ret"); time.sleep(3); key("meta_l")
for c in "dischi": key(c)
time.sleep(1); key("ret"); time.sleep(2)
click(285, 325); shot(1)   # Pool Kintsugi: il disco che manca è già scelto
click(588, 197); shot(2)   # Sostituisci il disco
click(738, 441); time.sleep(3); shot(3)
P
kill $pid 2>/dev/null; wait $pid 2>/dev/null
check build/sost1.log "[avviso] Kintsugi: manca il disco 1 del pool"
check build/sost1.log "Kintsugi: pool di sistema su ide1p1 (60 MB) montato"
check build/sost1.log "[ok] Kintsugi: disco 1 del pool sostituito con ahci0"
absent build/sost1.log "[PANIC]"
echo "--- avvio 2: solo il disco nuovo ---"
boot build/sost2.log "${nuovo[@]}"
kill $pid 2>/dev/null; wait $pid 2>/dev/null
check build/sost2.log "Kintsugi: pool di sistema su ahci0p1 (90 MB) montato, avvio n. 2"
check build/sost2.log "[avviso] Kintsugi: manca il disco 2 del pool"
absent build/sost2.log "blocchi persi"
absent build/sost2.log "[PANIC]"
exit $fail
