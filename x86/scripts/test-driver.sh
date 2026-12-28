#!/usr/bin/env bash
# Processo isolato per i driver (docs/driver-processo.md): il driver di prova comanda il dispositivo
# `edu` di QEMU, dietro un'IOMMU VT-d. Lascia il kernel di prova in build/: rifare build.sh.
set -uo pipefail
cd "$(dirname "$0")/.."
(cd ../apps/driver-prova && RUSTC_BOOTSTRAP=1 cargo build -q --release) || exit 1
KERNEL_FEATURES=driver-prova scripts/build.sh >/dev/null 2>&1 || exit 1
rm -f build/driver.log
timeout 200 qemu-system-x86_64 -machine q35 -device intel-iommu -snapshot \
  -drive file=build/haikuos.img,format=raw,if=none,id=d0 -device ide-hd,drive=d0,bus=ide.0 \
  -m 512M -display none -no-reboot -serial file:build/driver.log -device edu,dma_mask=0xffffffff \
  -fw_cfg name=opt/prova/driver,file=../apps/driver-prova/target/x86_64-scrivania/release/driver-prova >/dev/null 2>&1 &
pid=$!
for _ in $(seq 1 360); do grep -aqF -e "[driver] prova finita" -e "PANIC" build/driver.log 2>/dev/null && break; sleep 0.5; done
kill $pid 2>/dev/null; wait $pid 2>/dev/null
grep -a -E "driver|PANIC" build/driver.log
grep -aqF "[driver] registri, PCI e DMA ok" build/driver.log && grep -aqF "[driver] DMA fuori zona bloccato" build/driver.log && grep -aqF "[driver] fuori dal suo spazio: fermato" build/driver.log
