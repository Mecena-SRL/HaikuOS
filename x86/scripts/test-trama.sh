#!/usr/bin/env bash
# Trama in QEMU: l'ospite (Alice) scrive a Bob (peer sull'host, apps/messaggicore/examples/peer.rs
# su 127.0.0.1:4650 = 10.0.2.2:4650 per l'ospite). Il primo messaggio passa come busta cifrata
# (dal relay vero, porta 4651), poi il secondo viaggia nel tunnel WireGuard della conversazione, aperto alla
# finestra comune di 1 minuto (può volerci fino a ~1 minuto).
set -uo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"
fail=0
(cd ../trama && cargo build -q --example relay) || { echo "FALLITO build relay"; exit 1; }
(cd ../apps/messaggicore && cargo build -q --example peer) || { echo "FALLITO build peer"; exit 1; }
KERNEL_FEATURES=trama-test ./scripts/build.sh >/dev/null 2>&1 || { echo "FALLITO build"; exit 1; }
../trama/target/debug/examples/relay 4651 > build/trama-relay.log 2>&1 &
relay=$!
../apps/messaggicore/target/debug/examples/peer 127.0.0.1:4650 127.0.0.1:4651 > build/trama-peer.log 2>&1 &
peer=$!
L=build/trama.log; rm -f "$L"
timeout 240 qemu-system-x86_64 -snapshot -drive file=build/haikuos.img,format=raw,if=ide,index=0,media=disk \
  -m 512M -display none -no-reboot -serial file:"$L" -device VGA,vgamem_mb=16 \
  -netdev user,id=n0 -device virtio-net-pci,netdev=n0 >/dev/null 2>&1
kill "$peer" "$relay" 2>/dev/null
check() { if grep -qF "$2" "$1"; then echo "OK    $2"; else echo "FALLITO $2"; fail=1; fi; }
check "$L" "[ok] trama: primo incontro dal relay vero"
check "$L" "[ok] trama: tunnel diretto aperto nella finestra"
check build/trama-peer.log "DIRETTO: ciao diretto"
if grep -qE "PANIC|ECCEZIONE" "$L"; then echo "FALLITO eccezione"; fail=1; fi
exit $fail
