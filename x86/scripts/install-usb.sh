#!/usr/bin/env bash
# Scrive l'ISO di HaikuOS su una chiavetta USB (avviabile da BIOS e UEFI).
# Uso: sudo scripts/install-usb.sh /dev/sdX   (prima: scripts/mkiso.sh)
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
ISO="$ROOT/build/haikuos.iso"
DEV="${1:?uso: install-usb.sh /dev/sdX}"
[ -f "$ISO" ] || { echo "manca $ISO: esegui scripts/mkiso.sh"; exit 1; }
[ -b "$DEV" ] || { echo "non è un dispositivo a blocchi: $DEV"; exit 1; }
[ "$(id -u)" -eq 0 ] || { echo "servono i permessi di root"; exit 1; }
echo "ATTENZIONE: tutti i dati su $DEV verranno cancellati."
read -r -p "scrivi SI per continuare: " ok
[ "$ok" = SI ] || { echo "annullato"; exit 1; }
dd if="$ISO" of="$DEV" bs=4M conv=fsync status=progress
sync
echo "chiavetta pronta: avvia il computer da $DEV"
