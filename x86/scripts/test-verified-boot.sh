#!/usr/bin/env bash
# Avvio verificato: la ISO firmata parte; con un byte del kernel cambiato GRUB la rifiuta.
set -uo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"
boot() { rm -f build/vb.log; timeout ${T:-15} qemu-system-x86_64 -cdrom "$1" -m 512M -display none \
    -no-reboot -serial file:build/vb.log "${@:2}" >/dev/null 2>&1; }
fail=0
boot build/haikuos.iso
grep -qa "HaikuOS 0.1" build/vb.log && echo "OK    ISO firmata avviata (BIOS)" || { echo "FALLITO ISO firmata (BIOS)"; fail=1; }
T=40 boot build/haikuos.iso -bios /usr/share/ovmf/OVMF.fd
grep -qa "HaikuOS 0.1" build/vb.log && echo "OK    ISO firmata avviata (UEFI)" || { echo "FALLITO ISO firmata (UEFI)"; fail=1; }
# Un byte del kernel cambiato direttamente nella ISO (la firma .sig resta quella vecchia).
lba=$(xorriso -indev build/haikuos.iso -find /boot/kernel.bin -exec report_lba -- 2>/dev/null | awk -F, '/kernel.bin/{print $2+0}')
cp build/haikuos.iso build/bad.iso
printf X | dd of=build/bad.iso bs=1 seek=$((lba * 2048 + 4096)) conv=notrunc 2>/dev/null
boot build/bad.iso
if grep -qa "HaikuOS 0.1" build/vb.log; then echo "FALLITO kernel alterato avviato"; fail=1
elif grep -qa "signature" build/vb.log; then echo "OK    kernel alterato rifiutato da GRUB"
else echo "FALLITO nessun messaggio di firma da GRUB"; fail=1; fi
rm -f build/bad.iso
exit $fail
