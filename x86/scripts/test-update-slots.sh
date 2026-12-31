#!/usr/bin/env bash
# Slot A/B con GRUB (docs/aggiornamenti.md): 1) slot B rotto in prova → si torna da solo ad A;
# 2) slot B buono in prova → parte B e, dopo un minuto sano, il kernel lo conferma.
# Il kernel rotto è un file a caso ma firmato: GRUB lo accetta e la macchina si ferma.
# Requisiti: quelli di test-install-disk.sh. Prima scripts/mkiso.sh.
set -uo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"
export MTOOLS_SKIP_CHECK=1
sudo losetup -D
IMG=build/slots-test.img; rm -f "$IMG"; truncate -s 1G "$IMG"
rm -f build/slots-dati.img; truncate -s 64M build/slots-dati.img   # disco vuoto: il pool Kintsugi
L=$(sudo losetup -fP --show "$IMG")
echo "$L" | sudo bash scripts/install-disk.sh "$L" --yes | tail -1
sudo chmod a+rw "${L}p1" "${L}p3"
# QEMU scrive nel file: ciò che il dispositivo loop ha già letto va dimenticato.
env() { sudo blockdev --flushbufs "${L}p1"; mtype -i "${L}p1" ::/boot/grub/grubenv | grep -a "^haiku_$1=" | cut -d= -f2; }
arm() { # $1: kernel da mettere in B; $2: "b" per provarlo al prossimo avvio (di serie), "" per restare in A
    sudo blockdev --flushbufs "${L}p1"
    mmd -i "${L}p3" ::/boot 2>/dev/null
    mcopy -o -i "${L}p3" build/esp/boot/{loader.elf,kernel32.bin}{,.sig} ::/boot/
    mcopy -o -i "${L}p3" "$1" ::/boot/kernel.bin
    mcopy -o -i "${L}p3" "$1.sig" ::/boot/kernel.bin.sig
    echo 2 | mcopy -o -i "${L}p3" - ::/boot/build.txt
    mtype -i "${L}p1" ::/boot/grub/grubenv > build/grubenv
    grub-editenv build/grubenv set haiku_try="${2-b}"
    mcopy -o -i "${L}p1" build/grubenv ::/boot/grub/grubenv
    sync
}
boot() { # $1: secondi al massimo; $2: riga sulla seriale che basta a finire prima
    cp /usr/share/OVMF/OVMF_VARS_4M.fd build/slots-vars.fd; rm -f build/slots.log
    timeout "$1" qemu-system-x86_64 -machine q35 -m 512M -display none -no-reboot \
        -drive if=pflash,format=raw,readonly=on,file=/usr/share/OVMF/OVMF_CODE_4M.fd \
        -drive if=pflash,format=raw,file=build/slots-vars.fd \
        -drive file="$IMG",format=raw -drive file=build/slots-dati.img,format=raw -serial file:build/slots.log >/dev/null 2>&1 &
    local q=$!
    while kill -0 $q 2>/dev/null; do
        if grep -qa -- "$2" build/slots.log 2>/dev/null; then sleep 3; kill $q; break; fi
        sleep 1
    done
    wait $q 2>/dev/null
}
fail=0
ok() { if eval "$2"; then echo "OK    $1"; else echo "FALLITO $1"; fail=1; fi; }
export GNUPGHOME="$ROOT/build/gnupg"
head -c 4096 /dev/urandom > build/rotto.bin
gpg -q --batch --yes -u "HaikuOS boot test" --detach-sign build/rotto.bin
arm build/rotto.bin
boot 40 "avvio in corso"
ok "slot B rotto: tentativo consumato" '[ -z "$(env try)" ]'
boot 150 "non è partita"   # il PC si riavvia (o lo spegne chi lo usa): si riparte dallo slot buono
ok "slot B rotto: si torna ad A" '[ "$(env slot)" = a ] && [ "$(env boot)" = a ] && grep -qa "HaikuOS 0.1" build/slots.log'
ok "slot B rotto: il kernel se ne accorge e avvisa" 'grep -qa "non è partita" build/slots.log && [ -z "$(env tried)" ]'
# B senza `formato.txt` fa da sistema vecchio: A non deve scrivere nulla che B non legga. OLD_KERNEL (firmato
# accanto, .sig) mette in B un kernel vecchio vero, e il ritorno si prova fino in fondo.
ok "installato: A dice cosa legge" '[ "$(mtype -i "${L}p3" ::/boot/formato.txt 2>/dev/null)" = "" ] && sudo mtype -i "${L}p2" ::/boot/formato.txt | grep -q "^[2-9]"'
arm "${OLD_KERNEL:-build/esp/boot/kernel.bin}" ""
boot 150 "registro dei salvataggi "
ok "B vecchia dopo un aggiornamento: A scrive come prima" 'grep -qa "compressione LZ" build/slots.log && grep -qa "registro dei salvataggi spento" build/slots.log'
arm "${OLD_KERNEL:-build/esp/boot/kernel.bin}"
boot 150 "confermata dopo un avvio sano"
ok "ritorno al sistema vecchio: monta i dati" '[ "$(env boot)" = b ] && grep -qa "pool di sistema.*montato" build/slots.log && ! grep -qa "\[errore\] Kintsugi" build/slots.log'
mcopy -o -i "${L}p3" build/esp/boot/formato.txt ::/boot/; sync
arm build/esp/boot/kernel.bin
boot 150 "registro dei salvataggi "
ok "due copie nuove: Zstd e registro accesi" 'grep -qa "compressione Zstd" build/slots.log && grep -qa "registro dei salvataggi acceso" build/slots.log'
arm build/esp/boot/kernel.bin
boot 150 "confermata dopo un avvio sano"
ok "slot B buono: avviato" '[ "$(env boot)" = b ] && grep -qa "HaikuOS 0.1" build/slots.log'
ok "slot B buono: confermato dal kernel" '[ "$(env slot)" = b ]'
sudo losetup -d "$L"
rm -f "$IMG" build/slots-dati.img build/slots-vars.fd build/grubenv build/rotto.bin build/rotto.bin.sig
exit $fail
