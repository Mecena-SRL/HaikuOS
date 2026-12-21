#!/usr/bin/env bash
# Rete in QEMU (user networking): 1) virtio-net da sola; 2) e1000 (VirtualBox/QEMU) e virtio-net
# insieme su due reti diverse, DHCP su entrambe; 3) adattatore USB CDC-ECM su xHCI, con tastiera e mouse USB. Richiede build/haikuos.img (scripts/build.sh).
set -uo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"
fail=0
boot() { # $1 = log, resto = dispositivi
  local L=$1; shift; rm -f "$L"
  timeout 60 qemu-system-x86_64 -snapshot -drive file=build/haikuos.img,format=raw,if=ide,index=0,media=disk \
    -m 512M -display none -no-reboot -serial file:"$L" -device VGA,vgamem_mb=16 "$@" >/dev/null 2>&1
}
check() { if grep -qF "$2" "$1"; then echo "OK    $2"; else echo "FALLITO $2"; fail=1; fi; }
clean() { if grep -qE "PANIC|ECCEZIONE" "$1"; then echo "FALLITO eccezione in $1"; fail=1; fi; }

echo "--- 1: virtio-net ---"
L=build/vnet.log
boot $L -netdev user,id=n0 -device virtio-net-pci,netdev=n0
check $L "[ok] virtio-net: MAC 52:54:00:12:34:56"
check $L "[ok] virtio-net: dietro il canale mk"
check $L "[ok] DHCP: ip 10.0.2.15 router 10.0.2.2 dns 10.0.2.3 (virtio-net)"
check $L "[ok] scrivania configurata"
clean $L

echo "--- 2: e1000 + virtio-net su due reti ---"
L=build/net2.log
boot $L -netdev user,id=n0 -device e1000,netdev=n0 -netdev user,id=n1,net=10.0.3.0/24 -device virtio-net-pci,netdev=n1
check $L "[ok] e1000: MAC"
check $L "[ok] e1000: dietro il canale mk"
check $L "[ok] DHCP: ip 10.0.2.15 router 10.0.2.2 dns 10.0.2.3 (e1000)"
check $L "[ok] DHCP: ip 10.0.3.15 router 10.0.3.2 dns 10.0.3.3 (virtio-net)"
check $L "[ok] scrivania configurata"
clean $L

echo "--- 3: adattatore USB (CDC-ECM) su xHCI ---"
L=build/usbnet.log
# Tastiera e mouse USB su un altro controller: li prende usbhid, la rete resta a usbnet.
boot $L -device qemu-xhci,id=hid -device usb-kbd,bus=hid.0 -device usb-mouse,bus=hid.0 \
  -device qemu-xhci,id=xhci -netdev user,id=n0 -device usb-net,netdev=n0,bus=xhci.0
check $L "[ok] USB HID: 2 tra tastiere e mouse"
check $L "[ok] usb-net: MAC"
check $L "[ok] usb-net: dietro il canale mk"
check $L "[ok] DHCP: ip 10.0.2.15 router 10.0.2.2 dns 10.0.2.3 (usb-net)"
check $L "[ok] scrivania configurata"
clean $L
exit $fail
