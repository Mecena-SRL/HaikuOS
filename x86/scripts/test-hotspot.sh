#!/usr/bin/env bash
# Hotspot in QEMU con due macchine. Router: e1000 su rete utente (WAN) + virtio-net su un cavo
# virtuale (LAN). Client: solo virtio-net sul cavo; prende l'indirizzo dal DHCP del router e
# scarica l'aggiornamento da 10.0.2.2:8080 (host) passando per il NAT del router. Il router ha la
# scrivania attiva: l'inoltro gira dal ciclo principale e, quando questo è lento, dall'interrupt.
set -uo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"
fail=0
KERNEL_FEATURES=hotspot ./scripts/build.sh >/dev/null 2>&1 && cp build/haikuos.img build/router.img || { echo "FALLITO build router"; exit 1; }
KERNEL_FEATURES=net-test ./scripts/build.sh >/dev/null 2>&1 && cp build/haikuos.img build/client.img || { echo "FALLITO build client"; exit 1; }
D=build/updtest; rm -rf "$D"; mkdir -p "$D"
head -c 200000 /dev/urandom > "$D/haiku.img"
# Firma con il seme di prova pubblico (updfetch::TEST_SEED = [7; 32]), accettato solo da net-test.
printf '07%.0s' $(seq 32) | HAIKU_TEST_SIGN=1 cargo run -q --manifest-path ../devtools/Cargo.toml --bin devtools -- sign 3 "$D/haiku.img" > "$D/manifest.txt" || { echo "FALLITO firma"; exit 1; }
python3 -m http.server 8080 --bind 127.0.0.1 --directory "$D" >/dev/null 2>&1 &
srv=$!
# Due giri: router a 1 core (rete dall'interrupt del timer quando la scrivania è lenta) e a 8 core
# (rete su un core di sistema dedicato).
for SMP in 1 8; do
echo "-- router con $SMP core"
PORT=$((20000 + RANDOM % 20000))
R=build/hs-router.log; C=build/hs-client.log; rm -f "$R" "$C"
vm() { # $1 immagine, $2 log, $3 secondi, resto = dispositivi
  local img=$1 log=$2 t=$3; shift 3
  timeout "$t" qemu-system-x86_64 -snapshot -drive file="$img",format=raw,if=ide,index=0,media=disk \
    -m 512M -display none -no-reboot -serial file:"$log" -device VGA,vgamem_mb=16 "$@" >/dev/null 2>&1
}
vm build/router.img "$R" 200 -smp $SMP -netdev user,id=w -device e1000,netdev=w \
  -netdev socket,id=l,listen=127.0.0.1:$PORT -device virtio-net-pci,netdev=l &
router=$!
for _ in $(seq 120); do grep -qF "[ok] hotspot:" "$R" 2>/dev/null && break; sleep 1; done
vm build/client.img "$C" 150 -netdev socket,id=l,connect=127.0.0.1:$PORT -device virtio-net-pci,netdev=l,mac=52:54:00:aa:bb:cc
kill "$router" 2>/dev/null; wait "$router" 2>/dev/null
check() { if grep -qF "$2" "$1"; then echo "OK    $2"; else echo "FALLITO $2 ($1)"; fail=1; fi; }
check "$R" "[ok] hotspot: e1000 -> virtio-net, rete 192.168.77.0/24"
check "$R" "[avviso] rete nuova: gateway 10.0.2.2"
check "$C" "[ok] DHCP: ip 192.168.77.100 router 192.168.77.1 dns 10.0.2.3 (virtio-net)"
check "$R" "[avviso] nuovo dispositivo sull'hotspot: MAC 52:54:00:aa:bb:cc"
check "$C" "[ok] aggiornamento: build 3, 200000 byte, firma e SHA-256 verificati"
if [ $SMP = 8 ]; then check "$R" "[ok] rete: gira sul core di sistema 1"; fi
if [ $SMP = 8 ]; then check "$R" "[ok] rete: core di rete a riposo il"; grep -a "a riposo il" "$R"; fi
if [ $SMP = 8 ]; then
  check "$R" "[ok] rete: schede che svegliano il core da sole: 1"
  if grep -aqE "interrupt dalle schede: [1-9]" "$R"; then echo "OK    interrupt MSI-X della virtio-net arrivati"; else echo "FALLITO nessun interrupt MSI-X"; fail=1; fi
fi
for L in "$R" "$C"; do if grep -qE "PANIC|ECCEZIONE" "$L"; then echo "FALLITO eccezione in $L"; fail=1; fi; done
done
kill "$srv" 2>/dev/null
exit $fail
