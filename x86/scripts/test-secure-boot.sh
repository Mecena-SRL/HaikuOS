#!/usr/bin/env bash
# Secure Boot in QEMU con OVMF: chiave del progetto registrata nel firmware (PK/KEK/db).
# La ISO firmata parte; la stessa ISO con GRUB senza firma viene rifiutata dal firmware.
# Requisiti: ovmf, sbsigntool, mtools, virt-fw-vars (pip install virt-firmware). Prima: mkiso.sh.
set -uo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"
CODE=/usr/share/OVMF/OVMF_CODE_4M.secboot.fd C="${HAIKU_SB_CERT:-build/sb/db.crt}" G=6863b2c2-1d4e-4b4f-9a52-61a1c0ee5b07
virt-fw-vars -i /usr/share/OVMF/OVMF_VARS_4M.fd -o build/sb/vars.fd --secure-boot \
    --set-pk $G "$C" --add-kek $G "$C" --add-db $G "$C" >/dev/null 2>&1 || { echo "FALLITO virt-fw-vars"; exit 1; }
boot() { rm -f build/sb.log; cp build/sb/vars.fd build/sb/vars-run.fd
    timeout 40 qemu-system-x86_64 -machine q35,smm=on -m 512M -display none -no-reboot \
        -global driver=cfi.pflash01,property=secure,value=on \
        -drive if=pflash,format=raw,unit=0,readonly=on,file=$CODE \
        -drive if=pflash,format=raw,unit=1,file=build/sb/vars-run.fd \
        -cdrom "$1" -serial file:build/sb.log >/dev/null 2>&1; }
fail=0
boot build/haikuos.iso
grep -qa "HaikuOS 0.1" build/sb.log && echo "OK    ISO firmata avviata con Secure Boot" || { echo "FALLITO ISO firmata (Secure Boot)"; fail=1; }
# Stessa ISO, firma tolta da GRUB: il firmware deve rifiutarla.
cp build/haikuos.iso build/sb-bad.iso
efi="build/sb-bad.iso@@$(( $(xorriso -indev build/sb-bad.iso -report_el_torito plain 2>/dev/null \
    | awk '/boot img :.*UEFI/{print $NF}') * 2048 ))"
mcopy -n -i "$efi" ::/EFI/BOOT/BOOTX64.EFI build/sb/bad.efi
sbattach --remove build/sb/bad.efi >/dev/null && mcopy -o -i "$efi" build/sb/bad.efi ::/EFI/BOOT/BOOTX64.EFI
boot build/sb-bad.iso
grep -qa "HaikuOS" build/sb.log && { echo "FALLITO GRUB senza firma avviato"; fail=1; } \
    || echo "OK    GRUB senza firma rifiutato dal firmware"
rm -f build/sb-bad.iso build/sb/bad.efi build/sb/vars-run.fd
exit $fail
