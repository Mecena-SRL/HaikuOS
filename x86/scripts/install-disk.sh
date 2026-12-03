#!/usr/bin/env bash
# Installa HaikuOS su un disco (UEFI, GPT): partizione EFI FAT32 con GRUB + kernel.
# Uso:  install-disk.sh /dev/sdX          -> solo anteprima (non scrive nulla)
#       sudo install-disk.sh /dev/sdX --yes  -> cancella il disco e installa (chiede conferma)
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
DEV="${1:?uso: install-disk.sh /dev/sdX [--yes]}"
ISO="$ROOT/build/haikuos.iso"
[ -b "$DEV" ] || { echo "non è un disco a blocchi: $DEV"; exit 1; }
[ "$(lsblk -dno TYPE "$DEV")" = disk ] || { echo "$DEV non è un intero disco"; exit 1; }
ROOTDEV="$(findmnt -no SOURCE / | sed 's/[0-9]*$//;s/p[0-9]*$//')"
[ "$DEV" != "$ROOTDEV" ] || { echo "$DEV è il disco di sistema: rifiuto"; exit 1; }
[ -f "$ISO" ] || { echo "manca $ISO: esegui scripts/mkiso.sh"; exit 1; }
echo "Piano per $DEV ($(lsblk -dno SIZE "$DEV")):"
echo "  1. tabella GPT nuova (CANCELLA TUTTO)"
echo "  2. partizione 1: EFI FAT32, 256 MiB, con GRUB e kernel HaikuOS"
echo "  3. avvio: EFI/BOOT/BOOTX64.EFI (UEFI, Secure Boot spento)"
[ "${2:-}" = "--yes" ] || { echo "anteprima: aggiungi --yes per installare"; exit 0; }
read -r -p "digita il nome del disco ($DEV) per confermare: " ok
[ "$ok" = "$DEV" ] || { echo "annullato"; exit 1; }
for p in $(lsblk -lno NAME "$DEV" | tail -n +2); do umount "/dev/$p" 2>/dev/null || true; done
sgdisk --zap-all "$DEV" >/dev/null
sgdisk -n1:1MiB:+256MiB -t1:EF00 -c1:HAIKUOS-EFI "$DEV" >/dev/null
partprobe "$DEV"; sleep 1
PART="${DEV}1"; [ -b "$PART" ] || PART="${DEV}p1"
mkfs.fat -F32 -n HAIKUOS "$PART" >/dev/null
MNT="$(mktemp -d)"
mount "$PART" "$MNT"
trap 'umount "$MNT"; rmdir "$MNT"' EXIT
grub-install --target=x86_64-efi --removable --no-nvram \
  --efi-directory="$MNT" --boot-directory="$MNT/boot" >/dev/null
cp "$ROOT/build/loader.elf" "$ROOT/build/kernel.bin" "$MNT/boot/"
cp "$ROOT/scripts/grub.cfg" "$MNT/boot/grub/grub.cfg"
sync
echo "HaikuOS installato su $DEV. Avvia il PC da quel disco (UEFI)."
