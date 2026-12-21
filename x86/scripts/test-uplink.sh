#!/usr/bin/env bash
# Più reti insieme in QEMU: virtio-net (10.0.3.0/24) ed e1000 (10.0.2.0/24). Si stacca il cavo
# virtuale di virtio-net: il sistema deve passare a e1000; lo si riattacca: deve tornare.
set -uo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"
fail=0
KERNEL_FEATURES=uplink-test ./scripts/build.sh >/dev/null 2>&1 || { echo "FALLITO build"; exit 1; }
MON=$((20000 + RANDOM % 20000))
L=build/uplink.log; rm -f "$L"
timeout 200 qemu-system-x86_64 -snapshot -drive file=build/haikuos.img,format=raw,if=ide,index=0,media=disk \
  -m 512M -display none -no-reboot -serial file:"$L" -device VGA,vgamem_mb=16 \
  -monitor tcp:127.0.0.1:$MON,server,nowait \
  -netdev user,id=n0 -device e1000,netdev=n0 \
  -netdev user,id=n1,net=10.0.3.0/24 -device virtio-net-pci,netdev=n1,id=v0 >/dev/null 2>&1 &
vm=$!
wait_for() { # $1 testo, $2 occorrenze, $3 secondi
  local c
  for _ in $(seq "$3"); do c=$(grep -caF "$1" "$L" 2>/dev/null); [ "${c:-0}" -ge "$2" ] && return 0; sleep 1; done; return 1
}
mon() { exec 3<>/dev/tcp/127.0.0.1/$MON && echo "$1" >&3 && sleep 1 && exec 3>&-; }
check() { if [ "$1" = 0 ]; then echo "OK    $2"; else echo "FALLITO $2"; fail=1; fi; }
wait_for "[ok] uplink: virtio-net" 1 150; check $? "parte su virtio-net"
sleep 3; mon "set_link v0 off"
wait_for "[ok] uplink: e1000" 1 30; check $? "cavo staccato: passa a e1000"
mon "set_link v0 on"
wait_for "[ok] uplink: virtio-net" 2 30; check $? "cavo riattaccato: torna a virtio-net"
kill $vm 2>/dev/null; wait 2>/dev/null
grep -aF "[ok] uplink" "$L"
if grep -qaE "PANIC|ECCEZIONE" "$L"; then echo "FALLITO eccezione"; fail=1; fi
exit $fail
