#!/usr/bin/env bash
# IOMMU in QEMU (q35 con intel-iommu, poi amd-iommu): il disco AHCI isolato non scrive in una pagina vietata.
set -uo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"
KERNEL_FEATURES=iommu bash scripts/build.sh >/dev/null 2>&1 || exit 1
fail=0
one() { # dispositivo, log
local L=$2 pid; rm -f $L
timeout 120 qemu-system-x86_64 -machine q35 -device $1 -smp 2 -snapshot \
  -drive file=build/haikuos.img,format=raw,if=none,id=d0 -device ide-hd,drive=d0,bus=ide.0 \
  -m 256M -display none -no-reboot -serial file:$L >/dev/null 2>&1 &
pid=$!
for _ in $(seq 1 200); do grep -qE "IOMMU|PANIC|ECCEZIONE" $L 2>/dev/null && break; sleep 0.5; done
sleep 1; kill $pid 2>/dev/null; wait $pid 2>/dev/null
}
one intel-iommu build/iommu.log & one amd-iommu build/iommu-amd.log &
wait
for u in VT-d AMD-Vi; do
L=build/iommu.log; [ $u = VT-d ] || L=build/iommu-amd.log
grep -E "IOMMU|iommu|AHCI" $L
for pat in "[ok] IOMMU: $u attivo, DMA del disco fuori zona bloccato, dentro la zona ok"; do
  if grep -qF "$pat" $L; then echo "OK    $pat"; else echo "FALLITO $pat"; fail=1; fi
done
grep -qE "PANIC|ECCEZIONE" $L && { echo "FALLITO eccezione"; fail=1; }
done
# Torna all'immagine normale per gli altri test.
bash scripts/build.sh >/dev/null 2>&1
exit $fail
