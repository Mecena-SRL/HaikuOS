#!/usr/bin/env bash
# Disco GPT con una partizione EFI (FAT) col bootloader BOOTAA64.EFI: per UTM in modalità Virtualize
# (Mac con Apple Silicon) e per QEMU virt. Uso: scripts/make-disk.sh  -> build/haikuos-arm64.img
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"
cargo build --release
EFI=target/aarch64-unknown-uefi/release/haiku-uefi.efi
mkdir -p build
IMG=build/haikuos-arm64.img
rm -f "$IMG"
truncate -s 64M "$IMG"
sgdisk -Z -n 1:2048:0 -t 1:EF00 -c 1:HAIKU "$IMG" >/dev/null
# Partizione EFI: offset 2048 settori da 512 byte = 1 MiB.
OFF=$((2048 * 512))
SIZE=$(( $(stat -c %s "$IMG") - OFF ))
TMP=$(mktemp); truncate -s "$SIZE" "$TMP"
mkfs.vfat -n HAIKU "$TMP" >/dev/null
mmd -i "$TMP" ::/EFI ::/EFI/BOOT
mcopy -i "$TMP" "$EFI" ::/EFI/BOOT/BOOTAA64.EFI
dd if="$TMP" of="$IMG" bs=512 seek=2048 conv=notrunc status=none
rm -f "$TMP"
echo "$IMG pronto"
