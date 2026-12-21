#!/usr/bin/env bash
# Qualità del DNS: tempi, cache, nome inesistente, CNAME, server lento/muto, risposta con id falso.
# Richiede la CA di prova (la crea test-web.sh / test-tls.sh in build/tlstest). Log: build/dns-bench.log
set -uo pipefail
cd "$(dirname "$0")/.."
T=build/tlstest
[ -f $T/ca.der ] || { echo "manca $T/ca.der: lancia prima test-tls.sh o test-web.sh"; exit 1; }
KERNEL_FEATURES=dns-bench ./scripts/build.sh >/dev/null 2>&1 || { echo "FALLITO build"; exit 1; }
python3 scripts/dns-bench-server.py $T/srv.pem $T/srv.key > build/dns-bench-server.log 2>&1 &
dns=$!; sleep 1
L=build/dns-bench.log; rm -f $L
timeout 400 qemu-system-x86_64 -snapshot -drive file=build/haikuos.img,format=raw,if=ide,index=0,media=disk -m 512M -display none \
  -no-reboot -serial file:$L -device VGA,vgamem_mb=16 -netdev user,id=n0 -device virtio-net-pci,netdev=n0 >/dev/null 2>&1 &
q=$!
for _ in $(seq 1 780); do grep -qaF "[dns-bench] fine" $L 2>/dev/null && break; sleep 0.5; done
kill $q $dns 2>/dev/null; wait 2>/dev/null
grep -a "dns-bench\|avviso\] dns" $L; echo "--- domande arrivate al server:"; cat build/dns-bench-server.log
