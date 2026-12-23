#!/usr/bin/env bash
# I MacBook Pro con due schede grafiche: GRUB dice al firmware che parte un sistema Apple, e solo a loro.
# QEMU con OVMF, il nome di un Mac e il pezzo di firmware che manca (boot/finto-mac.rs). Dopo mkiso.sh.
set -uo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"
D=$(mktemp -d); trap 'rm -rf "$D"' EXIT
efi() { rustc --edition 2021 -O -C panic=abort --target x86_64-unknown-uefi "$@"; }
mkdir -p "$D/esp/EFI/BOOT" "$D/esp/boot/grub"
cp build/loader.elf build/kernel.bin build/kernel32.bin "$D/esp/boot/"
efi boot/setos.rs -o "$D/esp/boot/setos.efi" || exit 1
efi -C link-args=/subsystem:efi_boot_service_driver boot/finto-mac.rs -o "$D/esp/finto.efi" || exit 1
grub-mkimage -O x86_64-efi -p /boot/grub -o "$D/esp/EFI/BOOT/BOOTX64.EFI" \
    part_msdos fat normal test loadenv echo multiboot2 all_video gfxterm gfxmenu png font chain smbios search halt reboot serial
# prova VOCE DEL MENU, MACCHINA, ATTESO
prova() {
    local e="$D/$BASHPID"
    cp -r "$D/esp" "$e"
    { printf 'chainloader /finto.efi\nboot\n'; sed "s/^set timeout=5/set timeout=0/; s/^set default=0/set default=\"$1\"/" scripts/grub.cfg; } > "$e/boot/grub/grub.cfg"
    timeout 60 qemu-system-x86_64 -bios /usr/share/ovmf/OVMF.fd -m 512M -display none -no-reboot -net none \
        -smbios "type=1,product=${2/,/,,}" -drive "format=raw,file=fat:rw:$e" -serial "file:$e.log" >/dev/null 2>&1
    got=$(grep -a '^\[mac\]' "$e.log" | tr -d '\r' | paste -sd'|')
    if [ "$got" = "$3" ] && grep -qa "avviato in long mode" "$e.log"; then echo "OK    $2, «$1»: ${got:-niente}"
    else echo "FALLITO $2, «$1»: ${got:-niente}"; tail -5 "$e.log"; return 1; fi
}
prova "HaikuOS" MacBookPro16,1 "[mac] vendor = Apple Inc.|[mac] system = Mac OS X 10.9" & a=$!
prova "HaikuOS (grafica di base)" MacBookPro16,1 "" & b=$!
prova "HaikuOS" MacBookPro16,2 "" & c=$!
wait $a && wait $b && wait $c
