#!/usr/bin/env bash
# VPN client in QEMU (docs/rete-fusione.md): tunnel WireGuard verso un peer sull'host (boringtun,
# wg/examples/peer.rs su 127.0.0.1:51820 = 10.0.2.2 per l'ospite) con dentro un server web e un DNS.
# Il kernel (feature `vpn-test`) prova ogni scelta con le connessioni del Browser, 2 MB per pagina.
# Il peer tace per 30 s e torna; il secondo avvio dallo stesso disco deve ricollegarsi da solo.
# Ricompila il kernel: poi serve build.sh per tornare a quello normale.
set -uo pipefail
cd "$(dirname "$0")/.."
fail=0
(cd ../wg && cargo build -q --release --example peer --target-dir target) || { echo "FALLITO build peer"; exit 1; }
KERNEL_FEATURES=vpn-test ./scripts/build.sh >/dev/null 2>&1 || { echo "FALLITO build"; exit 1; }
cp build/haikuos.img build/vpn.img
disk=build/vpn-disk.img
rm -f $disk && truncate -s 64M $disk
peer=""; vm=""
trap 'kill $peer $vm 2>/dev/null' EXIT
peer_su() { ../wg/target/release/examples/peer 127.0.0.1:51820 >> build/vpn-peer.log 2>&1 & peer=$!; }
avvia() { # $1 registro
  rm -f "$1"
  timeout 300 qemu-system-x86_64 -snapshot -drive file=build/vpn.img,format=raw,if=ide,index=0,media=disk \
    -drive file=$disk,format=raw,if=ide,index=1,media=disk,snapshot=off \
    -m 512M -display none -no-reboot -serial file:"$1" -device VGA,vgamem_mb=16 \
    -netdev user,id=n0 -device virtio-net-pci,netdev=n0 >/dev/null 2>&1 &
  vm=$!
}
aspetta() { # $1 registro, $2 testo, $3 volte, $4 secondi
  local c
  for _ in $(seq $(($4 * 2))); do c=$(grep -caE "$2" "$1" 2>/dev/null); [ "${c:-0}" -ge "$3" ] && return 0; sleep 0.5; done; return 1
}
esito() { if [ "$1" = 0 ]; then echo "OK    $2"; else echo "FALLITO $2"; fail=1; fi; }
rm -f build/vpn-peer.log
L=build/vpn-1.log
peer_su; avvia $L
aspetta $L "vpn server tornato: |PANIC" 1 200
c() { grep -qaE "$1" "$L"; esito $? "$2"; }
c "\[ok\] vpn: collegata a 10.0.2.2" "stretta di mano con boringtun"
c "vpn rete precisa, app su tutte: 2048 KB" "le reti del file passano dal tunnel da sole (2 MB)"
c "vpn app su cavo: (0 KB|errore dopo 0 KB)" "un'app su «Cavo» non entra nel tunnel"
c "vpn app su vpn, nome dal suo dns: 2048 KB" "app su VPN: nome dal DNS del tunnel e pagina"
c "vpn app su vpn, fuori dalle sue reti: errore .*non è nelle reti della VPN" "app su VPN: niente fuori dalle sue reti"
c "vpn tutto, non ancora collegata: errore dopo 0 KB .*VPN non collegata" "per tutte le app: senza tunnel niente rete"
c "vpn tutto: 2048 KB" "per tutte le app: pagina dal tunnel"
c "vpn spenta, app su vpn: errore dopo 0 KB .*VPN non collegata" "spenta: l'app su VPN resta senza rete"
c "vpn: il server non risponde" "server muto: se ne accorge"
c "vpn server perso: errore dopo 0 KB .*VPN non collegata" "server perso: l'app su VPN resta senza rete"
c "vpn server tornato: 2048 KB" "server tornato: si ricollega da sola"
aspetta $L "vpn: configurazione salvata" 1 60; esito $? "configurazione salvata"
kill $vm; wait $vm 2>/dev/null
L2=build/vpn-2.log
avvia $L2
aspetta $L2 "\[ok\] vpn: collegata a 10.0.2.2" 1 90; esito $? "secondo avvio: configurazione dal disco e tunnel acceso"
kill $vm; wait $vm 2>/dev/null
grep -aE "vpn" $L
if grep -qaE "PANIC|ECCEZIONE" $L $L2; then echo "FALLITO eccezione"; fail=1; fi
exit $fail
