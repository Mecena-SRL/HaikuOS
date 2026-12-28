#!/usr/bin/env bash
# Terzo livello del DNS: niente server cifrati raggiungibili (853 e 443 chiuse), ripiego in chiaro con avviso.
# DNS in QEMU: un server DNS di prova sull'host (10.0.2.2:53 per l'ospite) risponde 10.0.2.2 a ogni
# nome; il kernel risolve aggiornamenti.haiku.test e scarica l'aggiornamento da quel nome.
set -uo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"
fail=0
KERNEL_FEATURES=dns-test ./scripts/build.sh >/dev/null 2>&1 || { echo "FALLITO build"; exit 1; }
D=build/updtest; rm -rf "$D"; mkdir -p "$D"
head -c 20000 /dev/urandom > "$D/haiku.img"
printf '07%.0s' $(seq 32) | HAIKU_TEST_SIGN=1 cargo run -q --manifest-path ../devtools/Cargo.toml --bin devtools -- sign 2 "$D/haiku.img" > "$D/manifest.txt" || { echo "FALLITO firma"; exit 1; }
python3 -m http.server 8080 --bind 127.0.0.1 --directory "$D" >/dev/null 2>&1 &
srv=$!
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
    print("domanda DNS", flush=True)
PY
dns=$!
sleep 1
L=build/dns.log; rm -f "$L"
timeout 240 qemu-system-x86_64 -snapshot -drive file=build/haikuos.img,format=raw,if=ide,index=0,media=disk \
  -m 512M -display none -no-reboot -serial file:"$L" -device VGA,vgamem_mb=16 \
  -netdev user,id=n0 -device virtio-net-pci,netdev=n0 >/dev/null 2>&1 &
vm=$!
while kill -0 $vm 2>/dev/null && ! grep -qaE "aggiornamento: |PANIC|ECCEZIONE" "$L"; do sleep 1; done
sleep 2; kill $vm "$srv" "$dns" 2>/dev/null
check() { if grep -qaF "$2" "$L"; then echo "OK    $2"; else echo "FALLITO $2"; fail=1; fi; }
check "$L" "[ok] dns: aggiornamenti.haiku.test -> 10.0.2.2 (in chiaro)"
check "$L" "[avviso] dns: i server cifrati non rispondono su questa rete, nomi risolti in chiaro"
check "$L" "[ok] aggiornamento: build 2, 20000 byte, firma e SHA-256 verificati"
if grep -qaE "PANIC|ECCEZIONE" "$L"; then echo "FALLITO eccezione"; fail=1; fi
exit $fail
