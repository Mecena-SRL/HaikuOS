#!/usr/bin/env bash
# Relay di Trama dentro il kernel, in QEMU: l'host lascia una busta nella cassetta (UDP 4651 inoltrata
# all'ospite) e la ritira con la richiesta firmata; il kernel la serve per 100 s.
set -uo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"
fail=0
(cd ../apps/messaggicore && cargo build -q --example relaycheck) || { echo "FALLITO build relaycheck"; exit 1; }
KERNEL_FEATURES=relay-test ./scripts/build.sh >/dev/null 2>&1 || { echo "FALLITO build"; exit 1; }
L=build/relay.log; rm -f "$L"
timeout 150 qemu-system-x86_64 -snapshot -drive file=build/haikuos.img,format=raw,if=ide,index=0,media=disk \
  -m 512M -display none -no-reboot -serial file:"$L" -device VGA,vgamem_mb=16 \
  -netdev user,id=n0,hostfwd=udp::4651-:4651 -device virtio-net-pci,netdev=n0 >/dev/null 2>&1 &
q=$!
../apps/messaggicore/target/debug/examples/relaycheck 127.0.0.1:4651 > build/relay-check.log 2>&1
wait "$q"
check() { if grep -qF "$2" "$1"; then echo "OK    $2"; else echo "FALLITO $2"; fail=1; fi; }
check build/relay-check.log "RITIRATA: la busta è uguale"
check "$L" "[trama] relay: buste in cassetta alla fine: 0"
if grep -qE "PANIC|ECCEZIONE" "$L"; then echo "FALLITO eccezione"; fail=1; fi
exit $fail
