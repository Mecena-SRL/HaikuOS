#!/usr/bin/env bash
# Aggiornamento in QEMU: DHCP, poi download di manifest.txt e haiku.img da un server locale
# (10.0.2.2:8080 = host) con verifica SHA-256. Il guest non raggiunge GitHub: prova locale.
set -uo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"
fail=0
KERNEL_FEATURES=net-test ./scripts/build.sh >/dev/null 2>&1 || { echo "FALLITO build"; exit 1; }
D=build/updtest; rm -rf "$D"; mkdir -p "$D"
head -c 20000 /dev/urandom > "$D/haiku.img"
printf 'build = 2\nsha256 = %s\n' "$(sha256sum "$D/haiku.img" | cut -d' ' -f1)" > "$D/manifest.txt"
python3 -m http.server 8080 --bind 127.0.0.1 --directory "$D" >/dev/null 2>&1 &
srv=$!
sleep 1
L=build/updtest.log; rm -f "$L"
timeout 240 qemu-system-x86_64 -snapshot -drive file=build/haikuos.img,format=raw,if=ide,index=0,media=disk \
  -m 512M -display none -no-reboot -serial file:"$L" -device VGA,vgamem_mb=16 \
  -netdev user,id=n0 -device virtio-net-pci,netdev=n0 >/dev/null 2>&1
kill "$srv" 2>/dev/null
check() { if grep -qF "$2" "$L"; then echo "OK    $2"; else echo "FALLITO $2"; fail=1; fi; }
check "$L" "[ok] DHCP: ip 10.0.2.15"
check "$L" "[ok] aggiornamento: build 2, 20000 byte, SHA-256 verificato"
if grep -qE "PANIC|ECCEZIONE" "$L"; then echo "FALLITO eccezione nel log"; fail=1; fi
grep -F "[avviso] aggiornamento" "$L"
exit $fail
