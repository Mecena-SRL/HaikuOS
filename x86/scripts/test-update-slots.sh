#!/usr/bin/env bash
# Slot A/B con GRUB (docs/aggiornamenti.md): 1) slot B rotto in prova → si torna da solo ad A;
# 2) slot B buono in prova → parte B e, dopo un minuto sano, il kernel lo conferma.
# Il kernel rotto è un file a caso: il loader lo salta e la macchina si ferma.
# Requisiti: quelli di test-install-disk.sh. Prima scripts/mkiso.sh.
set -uo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"
export MTOOLS_SKIP_CHECK=1
sudo losetup -D
IMG=build/slots-test.img; rm -f "$IMG"; truncate -s 1G "$IMG"
L=$(sudo losetup -fP --show "$IMG")
echo "$L" | sudo bash scripts/install-disk.sh "$L" --yes | tail -1
sudo chmod a+rw "${L}p1" "${L}p3"
env() { mtype -i "${L}p1" ::/boot/grub/grubenv | grep -a "^haiku_$1=" | cut -d= -f2; }
arm() { # $1: kernel da mettere in B
    mmd -i "${L}p3" ::/boot 2>/dev/null
    mcopy -o -i "${L}p3" build/loader.elf build/kernel32.bin ::/boot/
    mcopy -o -i "${L}p3" "$1" ::/boot/kernel.bin
    echo 2 | mcopy -o -i "${L}p3" - ::/boot/build.txt
    mtype -i "${L}p1" ::/boot/grub/grubenv > build/grubenv
    grub-editenv build/grubenv set haiku_try=b
    mcopy -o -i "${L}p1" build/grubenv ::/boot/grub/grubenv
}
boot() { # $1: secondi
    cp /usr/share/OVMF/OVMF_VARS_4M.fd build/slots-vars.fd
    timeout "$1" qemu-system-x86_64 -machine q35 -m 512M -display none -no-reboot \
        -drive if=pflash,format=raw,readonly=on,file=/usr/share/OVMF/OVMF_CODE_4M.fd \
        -drive if=pflash,format=raw,file=build/slots-vars.fd \
        -drive file="$IMG",format=raw -serial file:build/slots.log >/dev/null 2>&1
}
fail=0
ok() { if eval "$2"; then echo "OK    $1"; else echo "FALLITO $1"; fail=1; fi; }
head -c 4096 /dev/urandom > build/rotto.bin
arm build/rotto.bin
boot 40
ok "slot B rotto: tentativo consumato" '[ -z "$(env try)" ]'
boot 80   # il PC si riavvia (o lo spegne chi lo usa): si riparte dallo slot buono
ok "slot B rotto: si torna ad A" '[ "$(env slot)" = a ] && [ "$(env boot)" = a ] && grep -qa "HaikuOS 0.1" build/slots.log'
ok "slot B rotto: il kernel se ne accorge e avvisa" 'grep -qa "non è partita" build/slots.log && [ -z "$(env tried)" ]'
cp build/kernel.bin build/kbuono.bin
arm build/kbuono.bin
boot 90
ok "slot B buono: avviato" '[ "$(env boot)" = b ] && grep -qa "HaikuOS 0.1" build/slots.log'
ok "slot B buono: confermato dal kernel" '[ "$(env slot)" = b ]'
sudo losetup -d "$L"
rm -f "$IMG" build/slots-vars.fd build/grubenv build/rotto.bin build/kbuono.bin
exit $fail
