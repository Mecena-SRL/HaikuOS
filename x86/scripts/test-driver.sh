#!/usr/bin/env bash
# Processo isolato per i driver (docs/driver-processo.md): il driver di prova comanda il dispositivo
# `edu` di QEMU, dietro un'IOMMU VT-d, poi una AMD-Vi. Lascia il kernel di prova in build/: rifare build.sh.
set -uo pipefail
cd "$(dirname "$0")/.."
(cd ../apps/driver-prova && RUSTC_BOOTSTRAP=1 cargo build -q --release) || exit 1
KERNEL_FEATURES=driver-prova scripts/build.sh >/dev/null 2>&1 || exit 1
one() { # IOMMU, log
local L=$2; rm -f $L
timeout 200 qemu-system-x86_64 -machine q35 -device $1 -snapshot \
  -drive file=build/haikuos.img,format=raw,if=none,id=d0 -device ide-hd,drive=d0,bus=ide.0 \
  -m 512M -display none -no-reboot -serial file:$L -device edu,dma_mask=0xffffffff \
  -fw_cfg name=opt/prova/driver,file=../apps/driver-prova/target/x86_64-scrivania/release/driver-prova >/dev/null 2>&1 &
local pid=$!
for _ in $(seq 1 360); do grep -aqF -e "[driver] prova finita" -e "PANIC" $L 2>/dev/null && break; sleep 0.5; done
kill $pid 2>/dev/null; wait $pid 2>/dev/null
}
one intel-iommu build/driver.log & one amd-iommu build/driver-amd.log &
wait
bad=0
for L in build/driver.log build/driver-amd.log; do
  echo "--- $L"; grep -a -E "driver|PANIC" $L
  for p in "IOMMU: la scheda vede solo la sua memoria" "registri, PCI e DMA ok" "DMA fuori zona bloccato" "fuori dal suo spazio: fermato"; do
    grep -aqF "[driver] $p" $L || { echo "FALLITO $p"; bad=1; }
  done
done
exit $bad
