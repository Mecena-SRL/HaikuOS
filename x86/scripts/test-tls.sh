#!/usr/bin/env bash
# HTTPS in QEMU: CA di prova, certificato per aggiornamenti.haiku.test e dns.haiku.test, openssl
# s_server sull'host (10.0.2.2:8443) che serve manifest e immagine. Il kernel risolve il nome con
# il DNS cifrato, verifica il certificato con rustls e scarica l'aggiornamento.
# Due giri: 1) solo DNS su TLS (853); 2) 853 chiusa, solo DNS su HTTPS (443). Nessun DNS in chiaro:
# il nome si risolve solo se la strada cifrata funziona. Il ripiego in chiaro è in test-dns.sh.
set -uo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"
fail=0
T=build/tlstest; rm -rf "$T"; mkdir -p "$T"
o() { openssl "$@" >/dev/null 2>&1 || { echo "FALLITO openssl $1"; exit 1; }; }
o req -x509 -newkey ec -pkeyopt ec_paramgen_curve:P-256 -nodes -keyout "$T/ca.key" -out "$T/ca.pem" -days 2 -subj "/CN=HaikuOS test CA"
o x509 -in "$T/ca.pem" -outform DER -out "$T/ca.der"
o req -newkey ec -pkeyopt ec_paramgen_curve:P-256 -nodes -keyout "$T/srv.key" -out "$T/srv.csr" -subj "/CN=aggiornamenti.haiku.test"
printf 'subjectAltName=DNS:aggiornamenti.haiku.test,DNS:dns.haiku.test\n' > "$T/san.ext"
o x509 -req -in "$T/srv.csr" -CA "$T/ca.pem" -CAkey "$T/ca.key" -CAcreateserial -days 2 -extfile "$T/san.ext" -out "$T/srv.pem"
# Seconda CA, non fidata dal kernel: il server su 8444 deve essere rifiutato.
o req -x509 -newkey ec -pkeyopt ec_paramgen_curve:P-256 -nodes -keyout "$T/bad.key" -out "$T/bad.pem" -days 2 -subj "/CN=CA estranea"
o x509 -req -in "$T/srv.csr" -CA "$T/bad.pem" -CAkey "$T/bad.key" -CAcreateserial -days 2 -extfile "$T/san.ext" -out "$T/srv-bad.pem"
KERNEL_FEATURES=tls-test ./scripts/build.sh >/dev/null 2>&1 || { echo "FALLITO build"; exit 1; }
D=build/updtest; rm -rf "$D"; mkdir -p "$D"
head -c 20000 /dev/urandom > "$D/haiku.img"
printf '07%.0s' $(seq 32) | HAIKU_TEST_SIGN=1 cargo run -q --manifest-path ../devtools/Cargo.toml --bin devtools -- sign 2 "$D/haiku.img" > "$D/manifest.txt" || { echo "FALLITO firma"; exit 1; }
(cd "$D" && exec openssl s_server -accept 127.0.0.1:8443 -cert ../tlstest/srv.pem -key ../tlstest/srv.key -WWW -quiet) > build/tls-server.log 2>&1 &
srv=$!
(cd "$D" && exec openssl s_server -accept 127.0.0.1:8444 -cert ../tlstest/srv-bad.pem -key ../tlstest/srv.key -WWW -quiet) > build/tls-server-bad.log 2>&1 &
bad=$!
vm() { # $1 log; si spegne dopo l'ultima riga attesa
  rm -f "$1"
  timeout 300 qemu-system-x86_64 -snapshot -drive file=build/haikuos.img,format=raw,if=ide,index=0,media=disk \
    -m 512M -display none -no-reboot -serial file:"$1" -device VGA,vgamem_mb=16 \
    -netdev user,id=n0 -device virtio-net-pci,netdev=n0 >/dev/null 2>&1 &
  local pid=$!
  while kill -0 $pid 2>/dev/null && ! grep -qaE "tls: (certificato|errore)|PANIC|ECCEZIONE" "$1"; do sleep 1; done
  sleep 2; kill $pid 2>/dev/null; wait $pid 2>/dev/null
}
check() { if grep -qaF "$2" "$1"; then echo "OK    $2"; else echo "FALLITO $2 ($1)"; fail=1; fi; }
for mode in dot doh; do
  python3 scripts/dns-test-server.py $mode "$T/srv.pem" "$T/srv.key" > build/dns-$mode.log 2>&1 &
  dns=$!
  sleep 1
  L=build/tls-$mode.log
  vm "$L"
  kill "$dns" 2>/dev/null; wait "$dns" 2>/dev/null
  if [ $mode = dot ]; then check "$L" "[ok] dns: aggiornamenti.haiku.test -> 10.0.2.2 (cifrato, tls)"; fi
  if [ $mode = doh ]; then check "$L" "[ok] dns: aggiornamenti.haiku.test -> 10.0.2.2 (cifrato, https)"; fi
  check "$L" "[ok] aggiornamento: build 2, 20000 byte, firma e SHA-256 verificati"
  check "$L" "[ok] tls: certificato non fidato rifiutato"
  grep -aE "\[avviso\] (tls|aggiornamento|dns)" "$L"
  if grep -qaE "PANIC|ECCEZIONE" "$L"; then echo "FALLITO eccezione"; grep -aE -A3 "PANIC|ECCEZIONE" "$L"; fail=1; fi
done
grep -q "ua=''" build/dns-doh.log && echo "OK    doh senza User-Agent" || { echo "FALLITO doh User-Agent"; cat build/dns-doh.log; fail=1; }
kill "$srv" "$bad" 2>/dev/null
exit $fail
