#!/usr/bin/env bash
# Disco d'avvio UEFI ARM64 (GPT con una partizione EFI): caricatore e kernel. Si scrive com'è su una
# chiavetta. Uso: scripts/disco.sh [opzioni di cargo per il kernel, per esempio --features desk]
# -> build/haikuos-arm64-kernel.img. Servono mtools, dosfstools, gdisk e python3.
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"
cargo build --release --bin avvio
(cd .. && cargo build --release "$@")
mkdir -p build
python3 ../scripts/immagine.py ../target/aarch64-unknown-none/release/haiku-arm64 build/kernel.img
IMG=build/haikuos-arm64-kernel.img
FAT=build/esp.img
rm -f "$IMG" "$FAT"
truncate -s 63M "$FAT"
mkfs.vfat -F 32 -n HAIKUOS "$FAT" >/dev/null
mmd -i "$FAT" ::/EFI ::/EFI/BOOT ::/haikuos
mcopy -i "$FAT" target/aarch64-unknown-uefi/release/avvio.efi ::/EFI/BOOT/BOOTAA64.EFI
mcopy -i "$FAT" build/kernel.img ::/haikuos/kernel.img
truncate -s 65M "$IMG"
sgdisk -Z -n 1:2048:+63M -t 1:EF00 -c 1:HAIKUOS "$IMG" >/dev/null
dd if="$FAT" of="$IMG" bs=1M seek=1 conv=notrunc status=none
rm -f "$FAT"
echo "$IMG pronto"
