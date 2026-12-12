#!/usr/bin/env bash
# Installa HaikuOS su un disco (UEFI, GPT): partizione EFI FAT32 con GRUB + kernel.
# Uso:  install-disk.sh /dev/sdX          -> solo anteprima (non scrive nulla)
#       sudo install-disk.sh /dev/sdX --yes  -> cancella il disco e installa (chiede conferma)
# Requisiti: gdisk (sgdisk), dosfstools, mtools; prima scripts/mkiso.sh (prepara build/esp).
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
DEV="${1:?uso: install-disk.sh /dev/sdX [--yes]}"
[ -b "$DEV" ] || { echo "non è un disco a blocchi: $DEV"; exit 1; }
[[ "$(lsblk -dno TYPE "$DEV")" =~ ^(disk|loop)$ ]] || { echo "$DEV non è un intero disco"; exit 1; }
ROOTDEV="$(findmnt -no SOURCE / | sed 's/[0-9]*$//;s/p[0-9]*$//')"
[ "$DEV" != "$ROOTDEV" ] || { echo "$DEV è il disco di sistema: rifiuto"; exit 1; }
[ -f "$ROOT/build/esp/EFI/BOOT/BOOTX64.EFI" ] || { echo "manca build/esp: esegui scripts/mkiso.sh"; exit 1; }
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
partx -u "$DEV"; sleep 1
PART="${DEV}1"; [ -b "$PART" ] || PART="${DEV}p1"
mkfs.fat -F32 -n HAIKUOS "$PART" >/dev/null
# Niente mount: i file di build/esp (fatti da mkiso.sh, GRUB compreso) copiati con mtools.
export MTOOLS_SKIP_CHECK=1
mcopy -i "$PART" -s "$ROOT"/build/esp/* ::/ 2>/dev/null
sync
echo "HaikuOS installato su $DEV. Avvia il PC da quel disco (UEFI)."
