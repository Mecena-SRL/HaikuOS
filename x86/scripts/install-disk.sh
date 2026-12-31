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
echo "  2. partizione 1: EFI FAT32, 256 MiB, con GRUB; 2-3: slot di sistema A e B, 128 MiB"
echo "  3. avvio: EFI/BOOT/BOOTX64.EFI (UEFI; GRUB firmato, firma GPG sui file)"
[ "${2:-}" = "--yes" ] || { echo "anteprima: aggiungi --yes per installare"; exit 0; }
read -r -p "digita il nome del disco ($DEV) per confermare: " ok
[ "$ok" = "$DEV" ] || { echo "annullato"; exit 1; }
for p in $(lsblk -lno NAME "$DEV" | tail -n +2); do umount "/dev/$p" 2>/dev/null || true; done
sgdisk --zap-all "$DEV" >/dev/null
# Come apps/disks/src/install.rs, nomi compresi (il kernel cerca quelli): EFI, poi slot di sistema A e B (docs/aggiornamenti.md).
sgdisk -n1:1MiB:+256MiB -t1:EF00 -c1:EFI -n2:0:+128MiB -c2:HAIKU-A -n3:0:+128MiB -c3:HAIKU-B "$DEV" >/dev/null
partx -u "$DEV" 2>/dev/null || true; partx -a "$DEV" 2>/dev/null || true; sleep 1
P="$DEV"; [ -b "${DEV}1" ] || P="${DEV}p"
mkfs.fat -F32 -n HAIKUOS "${P}1" >/dev/null
mkfs.fat -F32 -s 1 -n HAIKU-A "${P}2" >/dev/null
mkfs.fat -F32 -s 1 -n HAIKU-B "${P}3" >/dev/null
# Niente mount: i file di build/esp (fatti da mkiso.sh, GRUB compreso) copiati con mtools.
# EFI: EFI/ e boot/grub/ con grubenv; slot A: il resto di boot/ e build.txt.
export MTOOLS_SKIP_CHECK=1
E="$ROOT/build/esp"; T=$(mktemp -d)
grub-editenv "$T/grubenv" set haiku_slot=a haiku_try= haiku_boot= haiku_dma=
echo "${HAIKU_BUILD:-1}" > "$T/build.txt"
mcopy -i "${P}1" -s "$E/EFI" ::/
mmd -i "${P}1" ::/boot
mcopy -i "${P}1" -s "$E/boot/grub" ::/boot/
mcopy -i "${P}1" "$T/grubenv" ::/boot/grub/
mmd -i "${P}2" ::/boot
mcopy -i "${P}2" "$T/build.txt" $(find "$E/boot" -maxdepth 1 -type f) ::/boot/
rm -rf "$T"
sync
echo "HaikuOS installato su $DEV. Avvia il PC da quel disco (UEFI)."
