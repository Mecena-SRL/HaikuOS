#!/usr/bin/env bash
# Tastiera e mouse USB su UHCI, OHCI, UHCI dietro un EHCI (companion), EHCI (high speed) e, dietro
# due hub in fila, su UHCI, OHCI e xHCI, senza PS/2
# (i8042=off): l'ingresso può arrivare solo dall'USB. Ogni caso muove il mouse, poi scrive «musica»,
# e lo schermo deve cambiare; il caso «niente» (nessun controller) non deve cambiare.
# Richiede: KERNEL_FEATURES=usb11 scripts/build.sh, Pillow. Risultati in build/usb11-*.
set -uo pipefail
cd "$(dirname "$0")/.."
# L'hub di QEMU è full speed: hub high speed e traduttori li provano solo i test di `ehci/`.
HUB="-device usb-hub,bus=u.0,port=1 -device usb-hub,bus=u.0,port=1.2 -device usb-kbd,bus=u.0,port=1.2.3,usb_version=1 -device usb-mouse,bus=u.0,port=1.1,usb_version=1"
KM="-device usb-kbd,bus=u.0,port=1,usb_version=1 -device usb-mouse,bus=u.0,port=2,usb_version=1"
caso() { # nome, riga attesa sulla seriale, argomenti di QEMU
  local n=build/usb11-$1 riga=$2 ok=1; shift 2
  rm -f $n.sock $n.log
  timeout 110 qemu-system-x86_64 -snapshot -machine pc,i8042=off -m 256M -display none -device VGA,vgamem_mb=64 \
    -drive file=build/haikuos.img,format=raw,if=ide -serial file:$n.log -qmp unix:$n.sock,server,nowait "$@" 2>$n.err &
  local pid=$!
  for _ in $(seq 1 180); do grep -qF -e "[desk] scrivania pronta" -e "[PANIC]" $n.log 2>/dev/null && break; sleep 0.5; done
  sleep 2
  python3 - $n <<'P' || ok=0
import json, socket, sys, time
from PIL import Image, ImageChops
n = sys.argv[1]; s = socket.socket(socket.AF_UNIX); s.connect(n + ".sock"); f = s.makefile("rw"); f.readline()
def cmd(c, **a):
    f.write(json.dumps({"execute": c, "arguments": a}) + "\n"); f.flush()
    while "return" not in (r := json.loads(f.readline())) and "error" not in r: pass
def shot(i): cmd("screendump", filename=f"{n}-{i}.ppm"); return Image.open(f"{n}-{i}.ppm").convert("RGB")
def key(k): cmd("send-key", keys=[{"type": "qcode", "data": k}]); time.sleep(0.3)
cmd("qmp_capabilities")
a = shot(0)
cmd("input-send-event", events=[{"type": "rel", "data": {"axis": x, "value": 60}} for x in "xy"]); time.sleep(1)
b = shot(1)
key("ret"); time.sleep(4); [key(k) for k in ["meta_l", *"musica"]]; time.sleep(1)
c = shot(2)
got = [ImageChops.difference(x, y).getbbox() is not None for x, y in ((a, b), (b, c))]
sys.exit(got != [not n.endswith("niente")] * 2)
P
  kill $pid 2>/dev/null; wait $pid 2>/dev/null
  [ -z "$riga" ] || grep -qF "$riga" $n.log || ok=0
  [ $ok = 1 ] && echo "OK    $n" || { echo "FALLITO $n"; return 1; }
}
fail=0
# Quattro macchine alla volta.
aspetta() { for p in "${pids[@]}"; do wait "$p" || fail=1; done; pids=(); }
pids=()
caso uhci "[ok] UHCI: 2 dispositivi, 2 tra tastiere e mouse" -device piix3-usb-uhci,id=u $KM & pids+=($!)
caso ohci "[ok] OHCI: 2 dispositivi, 2 tra tastiere e mouse" -device pci-ohci,id=u $KM & pids+=($!)
caso companion "[ok] EHCI: 0 dispositivi, 0 tra tastiere e mouse, 2 porte al companion" -device ich9-usb-ehci1,id=u -device ich9-usb-uhci1,masterbus=u.0,firstport=0 $KM & pids+=($!)
caso niente "" & pids+=($!)
aspetta
caso uhci-hub "[ok] UHCI: 2 dispositivi, 2 tra tastiere e mouse, 2 hub" -device piix3-usb-uhci,id=u $HUB & pids+=($!)
caso ohci-hub "[ok] OHCI: 2 dispositivi, 2 tra tastiere e mouse, 2 hub" -device pci-ohci,id=u $HUB & pids+=($!)
caso xhci-hub "[ok] hub USB alla porta 5.2: 8 porte" -device qemu-xhci,id=u $HUB & pids+=($!)
caso ehci "[ok] EHCI: 2 dispositivi, 2 tra tastiere e mouse" -device usb-ehci,id=u -device usb-kbd,bus=u.0,port=1 -device usb-mouse,bus=u.0,port=2 & pids+=($!)
aspetta
exit $fail
