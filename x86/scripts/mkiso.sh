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
# Firmware nel modulo GRUB "nvfw" (tar ustar, file non modificati con la loro licenza): sempre
# quello aperto della chiavetta Wi-Fi AR9271 (50 KB); NVIDIA solo nell'immagine di prova nv-ce
# (docs/gpu-nvidia.md, passo c). Il disco BIOS non cambia.
FEATURES="${KERNEL_FEATURES:-}"
FW_DIRS=(ath9k_htc)
if [[ " ${FEATURES//,/ } " == *" nv-ce "* ]]; then
    FW_DIRS+=(nvidia)
    cp ../firmware/nvidia/LICENCE.nvidia build/iso/boot/
fi
tar --format=ustar --owner=0 --group=0 --numeric-owner --sort=name --mtime=@0 \
    -cf build/iso/boot/nvfw.tar -C ../firmware --exclude='*.md' "${FW_DIRS[@]}"
# Avvio verificato: GRUB porta la chiave pubblica nel suo nucleo e rifiuta ogni file senza firma
# valida (grub.cfg, loader, kernel, moduli). Moduli e font solo dentro il nucleo: sul disco non
# c'è nulla da caricare senza firma. Chiave vera: GNUPGHOME + HAIKU_BOOT_KEY; altrimenti una di prova.
if [ -z "${HAIKU_BOOT_KEY:-}" ]; then
    export GNUPGHOME="$ROOT/build/gnupg" HAIKU_BOOT_KEY="HaikuOS boot test"
    [ -d "$GNUPGHOME" ] || { mkdir -m700 -p "$GNUPGHOME"
        gpg -q --batch --passphrase '' --quick-gen-key "$HAIKU_BOOT_KEY" rsa3072 sign never; }
    echo "avviso: chiave di avvio di prova (build/gnupg)"
fi
gpg -q --batch --yes --export "$HAIKU_BOOT_KEY" > build/boot.pub
find build/iso -type f -exec gpg -q --batch --yes -u "$HAIKU_BOOT_KEY" --detach-sign {} \;
grub-mkrescue -k build/boot.pub --install-modules="" --fonts="" --locales="" --themes="" \
    --modules="normal part_msdos part_gpt iso9660 search multiboot2 all_video gfxterm serial test echo pgp gcry_rsa gcry_sha256 gcry_sha512" \
    -o build/haikuos.iso build/iso
rm -rf build/iso
xorriso -indev build/haikuos.iso -report_el_torito plain 2>/dev/null | grep -q "UEFI" \
    || { echo "ISO senza avvio UEFI"; exit 1; }
echo "x86/build/haikuos.iso pronto"
