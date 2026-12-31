#!/usr/bin/env bash
# Dispositivi già collegati all'avvio (docs/thunderbolt-usb4.md §4). Il firmware dichiara rivolte all'esterno due
# porte (`porte-esterne.py`): dietro una c'è un SSD, dietro l'altra un dock con controller USB, tastiera e chiavetta.
# Una terza porta, non dichiarata, ha un SSD interno.
#  intel, amd) gli esterni non toccano ai driver di avvio e ricevono una finestra; l'SSD interno resta com'era;
#  niente) senza IOMMU: gli esterni valgono come interni, con un avviso;
#  schermo) la scheda video è dietro la porta esterna: la scrivania si vede, e la scheda non fa DMA;
#  normale) voce «senza protezione DMA»: come «niente», anche con la IOMMU nel computer.
set -uo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"
mkdir -p build
python3 scripts/porte-esterne.py build/avvio-ext.aml 4 5
for i in fuori dentro; do printf 'HAIKU-%s' $i >build/avvio-$i.img; truncate -s 16M build/avvio-$i.img; done
python3 -c "b=bytearray(1<<20); b[3:11]=b'HAIKUUSB'; b[510:512]=b'\x55\xaa'; open('build/avvio-usb.img','wb').write(b)"

run() { # nome, IOMMU o niente, evento da aspettare, altre opzioni di QEMU
  local n=$1 u=$2 last=$3 B=build/avvio-$1; shift 3
  rm -f $B.log $B.sock $B.png
  timeout 200 qemu-system-x86_64 -machine q35 ${u:+-device $u} -smp 2 -m 512M -snapshot -acpitable sig=SSDT,data=build/avvio-ext.aml \
    -global ICH9-LPC.acpi-pci-hotplug-with-bridge-support=off \
    -device pcie-root-port,id=rp1,chassis=1,slot=1,addr=4 -device pcie-root-port,id=rp2,chassis=2,slot=2,addr=5,bus-reserve=8,mem-reserve=32M \
    -device pcie-root-port,id=rp3,chassis=3,slot=3,addr=6 \
    -drive file=build/haikuos.img,format=raw,if=none,id=d0 -device ide-hd,drive=d0,bus=ide.0 \
    -drive file=build/avvio-dentro.img,format=raw,if=none,id=in -device nvme,serial=dentro,drive=in,bus=rp3 \
    -no-reboot -display none -serial file:$B.log -qmp unix:$B.sock,server=on,wait=off "$@" >/dev/null 2>$B.err &
  local q=$!
  python3 - $B "$last" <<'PY'
import json, socket, sys, time
B, last = sys.argv[1:]
for _ in range(100):
    try: s = socket.socket(socket.AF_UNIX); s.connect(B + ".sock"); break
    except OSError: time.sleep(0.1)
f = s.makefile("rw"); f.readline()
def cmd(c, **a):
    f.write(json.dumps({"execute": c, "arguments": a}) + "\n"); f.flush()
    while True:
        r = json.loads(f.readline())
        if "event" in r: continue
        if "error" in r: print("QMP", c, r["error"]["desc"])
        return
cmd("qmp_capabilities")
def wait(p, secs):
    for _ in range(secs * 5):
        t = open(B + ".log", "rb").read()
        if p.encode() in t: return True
        if b"[PANIC]" in t or b"[ECCEZIONE]" in t: return False
        time.sleep(0.2)
    return False
if wait("framebuffer VBE con desktop", 150) and wait(last, 20):
    time.sleep(2)
    cmd("screendump", filename=B + ".png", format="png")
    if last.startswith("[ok] USB esterno"):
        cmd("device_del", id="ssd"); wait("slot vuoto", 20)
cmd("quit")
PY
  wait $q 2>/dev/null
}
fuori() { # con schermo sul bus 0
  local n=$1 u=$2 last=$3
  run $n "$u" "$last" -vga none -device VGA,vgamem_mb=64 \
    -drive file=build/avvio-fuori.img,format=raw,if=none,id=out -device nvme,id=ssd,serial=fuori,drive=out,bus=rp1 \
    -device x3130-upstream,id=up,bus=rp2 -device xio3130-downstream,id=dp1,bus=up,chassis=4,slot=4 \
    -device qemu-xhci,id=xh,bus=dp1 -device usb-kbd,bus=xh.0 \
    -drive file=build/avvio-usb.img,format=raw,if=none,id=us -device usb-storage,bus=xh.0,drive=us
}
fail=0
check() { if grep -qaF -- "$2" build/avvio-$1.log; then echo "OK    $2"; else echo "FALLITO $1: $2"; fail=1; fi; }
none() { if grep -qaE -- "$2" build/avvio-$1.log; then echo "FALLITO $1: c'è «$2»"; fail=1; else echo "OK    niente «$2»"; fi; }
all() { # comuni
  echo "--- $1 ---"; grep -aE "IOMMU|PCIe:|hotplug|NVMe|esterno|USB HID" build/avvio-$1.log
  check $1 "framebuffer VBE con desktop"; none $1 "PANIC|ECCEZIONE\]|ERRORE\]"
  check $1 "porta 00:06.0 bus"; check $1 "occupata all'avvio (trattata come interna)"
}

KERNEL_FEATURES=iommu bash scripts/build.sh >build/avvio-build.log 2>&1 || { tail -30 build/avvio-build.log; exit 1; }
fuori intel intel-iommu "[ok] USB esterno" & fuori amd amd-iommu "[ok] USB esterno" &
wait
fuori niente "" "framebuffer VBE con desktop" &
run schermo intel-iommu "framebuffer VBE con desktop" -vga none -device bochs-display,vgamem=16M,bus=rp1 &
wait
for n in intel amd; do
  all $n
  check $n "porta 00:04.0 rivolta all'esterno, 1 dispositivi: chiusa prima dei driver, DMA negato dalla IOMMU"
  check $n "porta 00:05.0 rivolta all'esterno, 3 dispositivi: chiusa prima dei driver, DMA negato dalla IOMMU"
  check $n "[ok] NVMe: 1 dischi" # solo quello interno
  check $n "occupata all'avvio (trattata come appena inserita)"
  check $n "[ok] disco esterno est"; check $n "[ok] USB esterno"
  check $n "driver fermo, finestre revocate 1"; check $n "00:04.0: slot vuoto"
  none $n "ancora in uso|resta senza driver"
done
all niente
check niente "senza protezione DMA valgono come interni"; check niente "[ok] NVMe: 2 dischi"
none niente "chiusa prima dei driver|disco esterno est|USB esterno"
all schermo
check schermo "DMA negato dalla IOMMU, lo schermo è lì e resta acceso"; check schermo "(lo schermo resta acceso, senza DMA)"
# Uno schermo spento o vuoto darebbe un'immagine di pochi byte.
if [ "$(stat -c %s build/avvio-schermo.png 2>/dev/null || echo 0)" -gt 20000 ]; then echo "OK    la scrivania si vede"; else echo "FALLITO schermo vuoto"; fail=1; fi

# Lascia l'immagine normale per gli altri test, e la prova.
bash scripts/build.sh >build/avvio-build.log 2>&1 || { tail -30 build/avvio-build.log; exit 1; }
fuori normale intel-iommu "framebuffer VBE con desktop"
all normale
check normale "senza protezione DMA valgono come interni"; check normale "[ok] NVMe: 2 dischi"
none normale "chiusa prima dei driver"
exit $fail
