#!/usr/bin/env bash
# Crea x86/build/haikuos.iso avviabile da VM (BIOS/UEFI via GRUB, Multiboot2).
# Contenuto: loader Multiboot2 (x86/boot/loader.asm), kernel x86-64 e i686 come moduli, grub.cfg
# (con KERNEL_FEATURES=nv-ce anche il firmware NVIDIA come secondo modulo).
# Requisiti: nasm, binutils (ld), grub-mkrescue (grub-pc-bin, xorriso, mtools).
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"
# Senza grub-efi-amd64-bin la ISO parte solo da BIOS: UEFI (UTM, OVMF) non la vede.
[ -d /usr/lib/grub/x86_64-efi ] || { echo "manca grub-efi-amd64-bin (UEFI)"; exit 1; }
# Con grub-efi-ia32-bin grub-mkrescue aggiunge BOOTIA32.EFI: UEFI a 32 bit su CPU a 64 bit
# (Mac Intel 2006-2008, tablet Bay Trail). Da verificare su hardware vero.
[ -d /usr/lib/grub/i386-efi ] || echo "avviso: senza grub-efi-ia32-bin niente avvio da UEFI a 32 bit"
bash scripts/build.sh                       # kernel -> build/kernel.bin
bash scripts/build32.sh                     # kernel i686 -> build/kernel32.bin
nasm -f elf32 boot/loader.asm -o build/loader.o
ld -m elf_i386 -Ttext 0x1800000 -e _start -o build/loader.elf build/loader.o
rm -rf build/iso build/haikuos.iso
mkdir -p build/iso/boot/grub
cp build/loader.elf build/kernel.bin build/kernel32.bin build/iso/boot/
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
xorriso -indev build/haikuos.iso -report_el_torito plain 2>/dev/null | grep -q "UEFI" \
    || { echo "ISO senza avvio UEFI"; exit 1; }
echo "x86/build/haikuos.iso pronto"
