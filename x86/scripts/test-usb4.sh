#!/usr/bin/env bash
# USB4 comandato dal sistema (docs/thunderbolt-usb4.md §5): il gestore vero nel kernel vero, con router finti e severi
# (`tbolt/examples/rete.rs`, gli stessi dei test del crate) che leggono gli anelli dalla RAM della macchina.
#  a) con l'IOMMU: USB 3 da solo, PCIe dopo il permesso, SSD in Dischi, staccato; sospensione S3, e tutto di nuovo;
#  b) senza IOMMU: l'USB 3 si apre, il PCIe no.
set -uo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"
mkdir -p build
(cd ../tbolt && cargo build --example rete --message-format short >"$ROOT/build/usb4-rete.log" 2>&1) || { tail -30 build/usb4-rete.log; exit 1; }
RETE=$(cd ../tbolt && cargo build --example rete --message-format json 2>/dev/null | grep -o '"executable":"[^"]*"' | cut -d'"' -f4 | tail -1)
KERNEL_FEATURES="iommu usb4-test" bash scripts/build.sh >build/usb4-build.log 2>&1 || { tail -30 build/usb4-build.log; exit 1; }
[ -s build/tbolt.img ] || truncate -s 16M build/tbolt.img
run() { # $1 = nome, il resto = opzioni di QEMU
  local n=$1 B=build/usb4-$1; shift
  rm -f $B.log $B.sock $B.ram; truncate -s 0 $B.regs; truncate -s 1M $B.regs
  timeout 150 qemu-system-x86_64 -machine q35,memory-backend=ram -smp 2 -m 512M -snapshot "$@" \
    -object memory-backend-file,id=ram,size=512M,mem-path=$B.ram,share=on \
    -object memory-backend-file,id=tb,size=1M,mem-path=$B.regs,share=on -device ivshmem-plain,memdev=tb \
    -global ICH9-LPC.acpi-pci-hotplug-with-bridge-support=off -device pcie-root-port,id=rp1,chassis=1,slot=1 \
    -drive file=build/haikuos.img,format=raw,if=none,id=d0 -device ide-hd,drive=d0,bus=ide.0 \
    -blockdev driver=file,node-name=nf,filename=build/tbolt.img,read-only=on -blockdev driver=raw,node-name=nv,file=nf,read-only=on \
    -vga none -device VGA,vgamem_mb=64 -display none -no-reboot -serial file:$B.log -qmp unix:$B.sock,server=on,wait=off >/dev/null 2>$B.err &
  local q=$!
  "$RETE" $B.regs $B.ram $B.sock $B.log $n >$B.rete 2>&1
  kill $q 2>/dev/null; wait $q
  rm -f $B.ram
  echo "--- $n ---"; grep -aE "USB4|Thunderbolt|tbolt-test|IOMMU:|esterno|slot vuoto|PANIC" $B.log; cat $B.rete
}
fail=0
check() { if grep -qaF -- "$2" "$1"; then echo "OK    $2"; else echo "FALLITO $2"; fail=1; fi; }
never() { if grep -qaE -- "$2" "$1"; then echo "FALLITO c'è: $2"; fail=1; else echo "OK    manca $2"; fi; }
run con -device intel-iommu &
run senza &
wait
L=build/usb4-con
check $L.log "USB4: controller comandato dal sistema"
check $L.log 'elenco Ok([("USB4 8086:0b26", Aspetta)])'
check $L.log "avviso USB4 8086:0b26: se ti fidi"
check $L.log "consenti Ok(())"
check $L.log '("USB4 8086:0b26", Aperto)'
check $L.rete "PCIe e USB 3 aperti"
check $L.log "[ok] disco esterno"
check $L.log "slot vuoto"
check $L.log "[tbolt-test] risveglio"
sed '1,/tbolt-test\] risveglio/d' $L.log >$L-dopo.log
check $L-dopo.log "consenti Ok(())"
check $L-dopo.log "[ok] disco esterno"
check $L-dopo.log "elenco Ok([])"
check $L.rete "fase 8, errori [], avvisi non confermati 0"
never $L.log "PANIC|ECCEZIONE\]|ancora in uso"
L=build/usb4-senza
check $L.log 'consenti Err("serve la protezione DMA'
check $L.rete "USB 3 true, PCIe false"
check $L.rete "errori [], avvisi non confermati 0"
never $L.log "PANIC|ECCEZIONE\]|disco esterno"
exit $fail
