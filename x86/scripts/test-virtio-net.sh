#!/usr/bin/env bash
# virtio-net in QEMU: driver al boot e DHCP con il server di QEMU (user networking).
# Richiede build/haikuos.img (scripts/build.sh). Il guest non raggiunge GitHub: vedi docs/rete-aggiornamenti.md.
set -uo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"
fail=0
L=build/vnet.log
rm -f "$L"
timeout 60 qemu-system-x86_64 -snapshot -drive file=build/haikuos.img,format=raw,if=ide,index=0,media=disk \
  -m 512M -display none -no-reboot -serial file:"$L" -device VGA,vgamem_mb=16 \
  -netdev user,id=n0 -device virtio-net-pci,netdev=n0 >/dev/null 2>&1
check() { if grep -qF "$2" "$L"; then echo "OK    $2"; else echo "FALLITO $2"; fail=1; fi; }
check "$L" "[ok] virtio-net: MAC 52:54:00:12:34:56"
check "$L" "[ok] DHCP: ip 10.0.2.15 router 10.0.2.2 dns 10.0.2.3"
check "$L" "[ok] scrivania configurata"
if grep -qE "PANIC|ECCEZIONE" "$L"; then echo "FALLITO eccezione nel log"; fail=1; fi
exit $fail
