#!/usr/bin/env bash
# Crea x86/build/haikuos.iso avviabile da VM (BIOS/UEFI via GRUB, Multiboot2).
# Contenuto: loader Multiboot2 (x86/boot/loader.asm), kernel come modulo, grub.cfg
# (con KERNEL_FEATURES=nv-ce anche il firmware NVIDIA come secondo modulo).
# Requisiti: nasm, binutils (ld), grub-mkrescue (grub-pc-bin, xorriso, mtools).
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"
bash scripts/build.sh                       # kernel -> build/kernel.bin
nasm -f elf32 boot/loader.asm -o build/loader.o
ld -m elf_i386 -Ttext 0x1800000 -e _start -o build/loader.elf build/loader.o
rm -rf build/iso build/haikuos.iso
mkdir -p build/iso/boot/grub
cp build/loader.elf build/kernel.bin build/iso/boot/
cp scripts/grub.cfg build/iso/boot/grub/
# Solo immagine di prova nv-ce: firmware NVIDIA (file non modificati + LICENCE.nvidia) nel modulo
# GRUB "nvfw" (tar ustar); il disco BIOS non cambia. Vedi docs/gpu-nvidia.md, passo (c).
FEATURES="${KERNEL_FEATURES:-}"
if [[ " ${FEATURES//,/ } " == *" nv-ce "* ]]; then
    tar --format=ustar --owner=0 --group=0 --numeric-owner --sort=name --mtime=@0 \
        -cf build/iso/boot/nvfw.tar -C ../firmware nvidia
    cp ../firmware/nvidia/LICENCE.nvidia build/iso/boot/
fi
grub-mkrescue -o build/haikuos.iso build/iso
rm -rf build/iso
echo "x86/build/haikuos.iso pronto"
