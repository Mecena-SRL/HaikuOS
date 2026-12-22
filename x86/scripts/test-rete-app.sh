#!/usr/bin/env bash
# Preferenze di rete per app (docs/rete-fusione.md) in QEMU: e1000 (cavo) e usb-net insieme. Per ogni
# scelta il kernel apre 4 connessioni vere come il Browser e dice da quali schede sono uscite.
# Ricompila il kernel con la feature `vie-test`: poi serve build.sh per tornare a quello normale.
set -uo pipefail
cd "$(dirname "$0")/.."
KERNEL_FEATURES=vie-test ./scripts/build.sh >/dev/null 2>&1 || { echo "FALLITO build"; exit 1; }
cp build/haikuos.img build/rete-app.img
L=build/rete-app.log; rm -f "$L"
python3 -m http.server 8099 --bind 127.0.0.1 --directory scripts >/dev/null 2>&1 &
web=$!
timeout 200 qemu-system-x86_64 -snapshot -drive file=build/rete-app.img,format=raw,if=ide,index=0,media=disk \
  -m 512M -display none -no-reboot -serial file:"$L" -device VGA,vgamem_mb=16 \
  -netdev user,id=n0 -device e1000,netdev=n0 \
  -device qemu-xhci,id=xhci -netdev user,id=n1 -device usb-net,netdev=n1,bus=xhci.0 >/dev/null 2>&1 &
vm=$!
for _ in $(seq 180); do grep -qaE "vie no-modem: .*[0-9] ?$|PANIC" "$L" 2>/dev/null && break; sleep 1; done
sleep 1; kill $vm $web 2>/dev/null; wait 2>/dev/null
grep -aF "[ok] vie" "$L"
fail=0
check() { if grep -qaE "$1" "$L"; then echo "OK    $2"; else echo "FALLITO $2"; fail=1; fi; }
check "vie tutte: e1000 [1-3] usb-net [1-3]" "tutte: usa le due schede insieme"
check "vie cavo: e1000 4 usb-net 0" "solo cavo: mai su USB"
check "vie wifi: e1000 0 usb-net 0 errore .*solo il Wi-Fi" "solo Wi-Fi senza Wi-Fi: nessuna connessione, e lo dice"
check "vie no-modem: e1000 4 usb-net 0" "no modem: mai su USB finché c'è il cavo"
if grep -qaE "PANIC|ECCEZIONE" "$L"; then echo "FALLITO eccezione"; fail=1; fi
exit $fail
