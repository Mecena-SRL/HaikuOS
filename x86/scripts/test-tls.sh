#!/usr/bin/env bash
# HTTPS in QEMU: CA di prova, certificato per aggiornamenti.haiku.test, openssl s_server sull'host
# (10.0.2.2:8443) che serve manifest e immagine. Il kernel risolve il nome (DNS di prova),
# verifica il certificato con rustls e scarica l'aggiornamento.
set -uo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"
fail=0
T=build/tlstest; rm -rf "$T"; mkdir -p "$T"
o() { openssl "$@" >/dev/null 2>&1 || { echo "FALLITO openssl $1"; exit 1; }; }
o req -x509 -newkey ec -pkeyopt ec_paramgen_curve:P-256 -nodes -keyout "$T/ca.key" -out "$T/ca.pem" -days 2 -subj "/CN=HaikuOS test CA"
o x509 -in "$T/ca.pem" -outform DER -out "$T/ca.der"
o req -newkey ec -pkeyopt ec_paramgen_curve:P-256 -nodes -keyout "$T/srv.key" -out "$T/srv.csr" -subj "/CN=aggiornamenti.haiku.test"
printf 'subjectAltName=DNS:aggiornamenti.haiku.test\n' > "$T/san.ext"
o x509 -req -in "$T/srv.csr" -CA "$T/ca.pem" -CAkey "$T/ca.key" -CAcreateserial -days 2 -extfile "$T/san.ext" -out "$T/srv.pem"
# Seconda CA, non fidata dal kernel: il server su 8444 deve essere rifiutato.
o req -x509 -newkey ec -pkeyopt ec_paramgen_curve:P-256 -nodes -keyout "$T/bad.key" -out "$T/bad.pem" -days 2 -subj "/CN=CA estranea"
o x509 -req -in "$T/srv.csr" -CA "$T/bad.pem" -CAkey "$T/bad.key" -CAcreateserial -days 2 -extfile "$T/san.ext" -out "$T/srv-bad.pem"
KERNEL_FEATURES=tls-test ./scripts/build.sh >/dev/null 2>&1 || { echo "FALLITO build"; exit 1; }
D=build/updtest; rm -rf "$D"; mkdir -p "$D"
head -c 20000 /dev/urandom > "$D/haiku.img"
printf '07%.0s' $(seq 32) | cargo run -q --manifest-path ../devtools/Cargo.toml --bin devtools -- sign 2 "$D/haiku.img" > "$D/manifest.txt" || { echo "FALLITO firma"; exit 1; }
(cd "$D" && exec openssl s_server -accept 127.0.0.1:8443 -cert ../tlstest/srv.pem -key ../tlstest/srv.key -WWW -quiet) > build/tls-server.log 2>&1 &
srv=$!
(cd "$D" && exec openssl s_server -accept 127.0.0.1:8444 -cert ../tlstest/srv-bad.pem -key ../tlstest/srv.key -WWW -quiet) > build/tls-server-bad.log 2>&1 &
bad=$!
python3 - > build/dns-server.log 2>&1 <<'PY' &
import socket
s = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
s.bind(("127.0.0.1", 53))
while True:
    q, a = s.recvfrom(512)
    i = 12
    while q[i]:
        i += 1 + q[i]
    i += 5
    r = q[:2] + b"\x81\x80" + q[4:6] + b"\x00\x01\x00\x00\x00\x00" + q[12:i]
    r += b"\xc0\x0c\x00\x01\x00\x01\x00\x00\x00\x3c\x00\x04" + bytes([10, 0, 2, 2])
    s.sendto(r, a)
PY
dns=$!
sleep 1
L=build/tls.log; rm -f "$L"
timeout 300 qemu-system-x86_64 -snapshot -drive file=build/haikuos.img,format=raw,if=ide,index=0,media=disk \
  -m 512M -display none -no-reboot -serial file:"$L" -device VGA,vgamem_mb=16 \
  -netdev user,id=n0 -device virtio-net-pci,netdev=n0 >/dev/null 2>&1
kill "$srv" "$bad" "$dns" 2>/dev/null
check() { if grep -qaF "$2" "$L"; then echo "OK    $2"; else echo "FALLITO $2"; fail=1; fi; }
check "$L" "[ok] dns: aggiornamenti.haiku.test -> 10.0.2.2"
check "$L" "[ok] aggiornamento: build 2, 20000 byte, firma e SHA-256 verificati"
check "$L" "[ok] tls: certificato non fidato rifiutato"
grep -aE "\[avviso\] (tls|aggiornamento)" "$L"
if grep -qaE "PANIC|ECCEZIONE" "$L"; then echo "FALLITO eccezione"; grep -aE -A3 "PANIC|ECCEZIONE" "$L"; fail=1; fi
exit $fail
