#!/bin/bash
# La ISO avviata come chiavetta USB con UEFI (come su un Mac tenendo Alt) arriva fino al kernel.
# Uso: x86/scripts/test-iso-usb.sh [iso]   (senza KVM ci vogliono un paio di minuti)
set -euo pipefail
cd "$(dirname "$0")/.."
iso=${1:-build/haikuos.iso} log=build/iso-usb.log
rm -f "$log"
timeout 240 qemu-system-x86_64 -machine q35 -cpu Haswell -smp 4 -m 4G -bios /usr/share/ovmf/OVMF.fd -display none \
    -serial file:"$log" -device qemu-xhci -drive if=none,id=u,file="$iso",format=raw,snapshot=on \
    -device usb-storage,drive=u,bootindex=1 >/dev/null 2>&1 &
q=$!
trap 'kill $q 2>/dev/null || true' EXIT
while kill -0 $q 2>/dev/null; do
    grep -aq 'framebuffer VBE con desktop' "$log" 2>/dev/null && { echo "ISO da chiavetta: OK"; exit 0; }
    sleep 5
done
echo "ISO da chiavetta: non arriva alla scrivania"; tail -c 600 "$log"; exit 1
