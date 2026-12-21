#!/usr/bin/env bash
# VPN in QEMU: il kernel apre un tunnel WireGuard verso un peer di prova sull'host
# (boringtun, wg/examples/peer.rs su 127.0.0.1:51820 = 10.0.2.2 per l'ospite) e fa un ping dentro.
set -uo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"
fail=0
(cd ../wg && cargo build -q --example peer) || { echo "FALLITO build peer"; exit 1; }
KERNEL_FEATURES=vpn-test ./scripts/build.sh >/dev/null 2>&1 || { echo "FALLITO build"; exit 1; }
../wg/target/debug/examples/peer 127.0.0.1:51820 > build/vpn-peer.log 2>&1 &
peer=$!
L=build/vpn.log; rm -f "$L"
timeout 90 qemu-system-x86_64 -snapshot -drive file=build/haikuos.img,format=raw,if=ide,index=0,media=disk \
  -m 512M -display none -no-reboot -serial file:"$L" -device VGA,vgamem_mb=16 \
  -netdev user,id=n0 -device virtio-net-pci,netdev=n0 >/dev/null 2>&1
kill "$peer" 2>/dev/null
check() { if grep -qF "$2" "$1"; then echo "OK    $2"; else echo "FALLITO $2"; fail=1; fi; }
check "$L" "[ok] vpn: tunnel WireGuard attivo, il peer risponde"
check build/vpn-peer.log "ping dal tunnel, rispondo"
if grep -qE "PANIC|ECCEZIONE" "$L"; then echo "FALLITO eccezione"; fail=1; fi
exit $fail
