#!/usr/bin/env bash
# Aggiornamento in QEMU: DHCP, poi download di manifest.txt e haiku.img da un server locale
# (10.0.2.2:8080 = host) con verifica di firma e SHA-256. Il guest non raggiunge GitHub: prova locale.
set -uo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"
fail=0
KERNEL_FEATURES=net-test ./scripts/build.sh >/dev/null 2>&1 || { echo "FALLITO build"; exit 1; }
D=build/updtest; rm -rf "$D"; mkdir -p "$D"
head -c 20000 /dev/urandom > "$D/haiku.img"
# Firma con il seme di prova pubblico (updfetch::TEST_SEED = [7; 32]), accettato solo da net-test.
printf '07%.0s' $(seq 32) | HAIKU_TEST_SIGN=1 cargo run -q --manifest-path ../devtools/Cargo.toml --bin devtools -- sign 2 "$D/haiku.img" > "$D/manifest.txt" || { echo "FALLITO firma"; exit 1; }
python3 -m http.server 8080 --bind 127.0.0.1 --directory "$D" >/dev/null 2>&1 &
srv=$!
sleep 1
run() { # $1 = log, resto = dispositivi
  local L=$1; shift; rm -f "$L"
  timeout 240 qemu-system-x86_64 -snapshot -drive file=build/haikuos.img,format=raw,if=ide,index=0,media=disk \
    -m 512M -display none -no-reboot -serial file:"$L" -device VGA,vgamem_mb=16 "$@" >/dev/null 2>&1 &
  local vm=$!
  while kill -0 $vm 2>/dev/null && ! grep -qaE "aggiornamento: |PANIC|ECCEZIONE" "$L"; do sleep 1; done
  sleep 2; kill $vm 2>/dev/null; wait $vm 2>/dev/null
}
run build/updtest.log -netdev user,id=n0 -device virtio-net-pci,netdev=n0
run build/updtest-usb.log -device qemu-xhci,id=xhci -netdev user,id=n0 -device usb-net,netdev=n0,bus=xhci.0
kill "$srv" 2>/dev/null
check() { if grep -qF "$2" "$1"; then echo "OK    $2 ($1)"; else echo "FALLITO $2 ($1)"; fail=1; fi; }
for L in build/updtest.log build/updtest-usb.log; do
  check "$L" "[ok] DHCP: ip 10.0.2.15"
  check "$L" "[ok] aggiornamento: build 2, 20000 byte, firma e SHA-256 verificati"
  if grep -qE "PANIC|ECCEZIONE" "$L"; then echo "FALLITO eccezione in $L"; fail=1; fi
  grep -F "[avviso] aggiornamento" "$L"
done
exit $fail
