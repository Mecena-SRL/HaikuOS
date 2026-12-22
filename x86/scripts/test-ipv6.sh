#!/usr/bin/env bash
# IPv6 in QEMU (docs/internet.md). Due avvii del kernel con la feature ipv6-test:
#  1) slirp di QEMU con IPv6 (prefisso fec0::/64, router fe80::2): indirizzo SLAAC vero; l'host
#     non ha IPv6, quindi le connessioni IPv6 di slirp falliscono e si deve ripiegare su IPv4.
#  2) slirp solo IPv4 più router e host IPv6 in Python sullo stesso hub (ipv6-test-net.py):
#     pagina da fec0::2 per IPv6 e da 10.0.2.2 per IPv4, nome con A+AAAA (vince IPv6), nome con
#     AAAA irraggiungibile (ripiego su IPv4 dopo il vantaggio di 300 ms).
# DNS di prova sull'host (porta 53, serve root). Si chiude da solo.
set -uo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"
fail=0
KERNEL_FEATURES=ipv6-test ./scripts/build.sh >/dev/null 2>&1 || { echo "FALLITO build"; exit 1; }
P=17656
boot() { # $1 log, poi i netdev
  local L=$1; shift; rm -f "$L"
  timeout 240 qemu-system-x86_64 -snapshot -drive file=build/haikuos.img,format=raw,if=ide,index=0,media=disk \
    -m 512M -display none -no-reboot -serial file:"$L" -device VGA,vgamem_mb=16 "$@" >/dev/null 2>&1 &
  local pid=$!
  for _ in $(seq 1 480); do grep -qaF -e "ipv6-test: fine" -e "[PANIC]" -e "nessun indirizzo SLAAC" "$L" 2>/dev/null && break; kill -0 $pid 2>/dev/null || break; sleep 0.5; done
  kill $pid 2>/dev/null; wait $pid 2>/dev/null
}
check() { if grep -qaE "$2" "$1"; then echo "OK    $(grep -aoE "$2" "$1" | head -1)"; else echo "FALLITO $2"; fail=1; fi; }
SL='\[ok\] ipv6: slaac fec0::5054:ff:fe12:3456 via fe80::2'

python3 scripts/ipv6-test-net.py > build/ipv6-net1.log 2>&1 & srv=$!; sleep 1
boot build/ipv6-slirp.log -netdev user,id=n0 -device virtio-net-pci,netdev=n0
kill $srv 2>/dev/null; wait $srv 2>/dev/null
L=build/ipv6-slirp.log; echo "-- slirp con IPv6"
check $L "$SL"
check $L 'http://10.0.2.2:8086/ -> 200 in [0-9]+ ms: ciao da 127.0.0.1 via ipv4'
check $L 'http://doppio.haiku.test:8086/ -> 200 in [0-9]+ ms: ciao da 127.0.0.1 via ipv4'

python3 scripts/ipv6-test-net.py $P > build/ipv6-net2.log 2>&1 & srv=$!; sleep 1
boot build/ipv6.log -netdev user,id=u0,ipv4=on,ipv6=off \
  -netdev dgram,id=d0,local.type=inet,local.host=127.0.0.1,local.port=$((P-1)),remote.type=inet,remote.host=127.0.0.1,remote.port=$P \
  -netdev hubport,id=h0,hubid=0,netdev=u0 -netdev hubport,id=h1,hubid=0,netdev=d0 -netdev hubport,id=h2,hubid=0 \
  -device virtio-net-pci,netdev=h2
kill $srv 2>/dev/null; wait $srv 2>/dev/null
L=build/ipv6.log; echo "-- IPv6 dall'host di prova"
check $L "$SL"
check $L 'http://\[fec0::2\]:8086/ -> 200 in [0-9]+ ms: ciao da fec0::5054:ff:fe12:3456 via ipv6'
check $L 'http://10.0.2.2:8086/ -> 200 in [0-9]+ ms: ciao da 127.0.0.1 via ipv4'
check $L 'http://doppio.haiku.test:8086/ -> 200 in [0-9]+ ms: ciao da fec0::5054:ff:fe12:3456 via ipv6'
check $L 'http://rotto6.haiku.test:8086/ -> 200 in [0-9]+ ms: ciao da 127.0.0.1 via ipv4'
for L in build/ipv6-slirp.log build/ipv6.log; do
  if grep -qaE "PANIC|ECCEZIONE" "$L"; then echo "FALLITO eccezione in $L"; fail=1; fi
done
exit $fail
