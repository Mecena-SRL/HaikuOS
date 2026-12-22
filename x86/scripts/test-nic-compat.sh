#!/usr/bin/env bash
# Schede di rete dei driver sans-io (nicdrv/, docs/rete-driver-linux.md) in QEMU, ognuna nella sua
# corazza e dietro il canale mk, con DHCP: 1) RTL8139; 2) PCnet (come VirtualBox); 3) igb (82576), e1000e (82574L);
# 4) le tre insieme su tre reti; 5) schede senza driver (vmxnet3, tulip) riconosciute dal catalogo.
# Richiede build/haikuos.img (scripts/build.sh).
set -uo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"
fail=0
boot() { # $1 = log, resto = dispositivi
  local L=$1; shift; rm -f "$L"
  timeout 90 qemu-system-x86_64 -snapshot -drive file=build/haikuos.img,format=raw,if=ide,index=0,media=disk \
    -m 512M -display none -no-reboot -serial file:"$L" -device VGA,vgamem_mb=16 "$@" >/dev/null 2>&1
}
check() { if grep -qF "$2" "$1"; then echo "OK    $2"; else echo "FALLITO $2"; fail=1; fi; }
clean() {
  if grep -qE "PANIC|ECCEZIONE" "$1"; then echo "FALLITO eccezione in $1"; fail=1; fi
  if grep -qF "corazza chiusa" "$1"; then echo "FALLITO $(grep -F 'corazza chiusa' "$1")"; fail=1; fi
}

# Gli avvii non dipendono l'uno dall'altro: al massimo un QEMU per core, poi si leggono i registri.
NICS="rtl8139 pcnet igb e1000e"
MAX=$(nproc)
par() { while [ "$(jobs -rp | wc -l)" -ge "$MAX" ]; do wait -n; done; boot "$@" & }
for nic in $NICS; do
  par build/nic-$nic.log -netdev user,id=n0 -device $nic,netdev=n0,mac=52:54:00:aa:bb:01
done
par build/nic-tre.log -netdev user,id=n0 -device rtl8139,netdev=n0 \
  -netdev user,id=n1,net=10.0.3.0/24 -device pcnet,netdev=n1 \
  -netdev user,id=n2,net=10.0.4.0/24 -device igb,netdev=n2
par build/nic-ignote.log -netdev user,id=n0 -device vmxnet3,netdev=n0 -netdev user,id=n1 -device tulip,netdev=n1
wait

for nic in $NICS; do
  echo "--- $nic ---"
  L=build/nic-$nic.log
  check $L "[ok] catalogo schede di rete:"
  check $L "[ok] $nic: nella corazza"
  check $L "[ok] $nic: MAC 52:54:00:aa:bb:01"
  check $L "[ok] $nic: dietro il canale mk"
  check $L "[ok] DHCP: ip 10.0.2.15 router 10.0.2.2 dns 10.0.2.3 ($nic)"
  check $L "[ok] scrivania configurata"
  clean $L
done

echo "--- rtl8139 + pcnet + igb su tre reti ---"
L=build/nic-tre.log
check $L "[ok] DHCP: ip 10.0.2.15 router 10.0.2.2 dns 10.0.2.3 (rtl8139)"
check $L "[ok] DHCP: ip 10.0.3.15 router 10.0.3.2 dns 10.0.3.3 (pcnet)"
check $L "[ok] DHCP: ip 10.0.4.15 router 10.0.4.2 dns 10.0.4.3 (igb)"
check $L "[ok] scrivania configurata"
clean $L

echo "--- schede senza driver: riconosciute dal catalogo ---"
L=build/nic-ignote.log
check $L "[rete] Ethernet 15ad:07b0: famiglia Linux vmxnet3/vmxnet3_drv, da fare"
check $L "[rete] Ethernet 1011:0019: famiglia Linux ethernet/dec/tulip, da fare"
check $L "[ok] scrivania configurata"
clean $L

exit $fail
