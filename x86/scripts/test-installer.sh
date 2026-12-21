#!/usr/bin/env bash
# «Installa HaikuOS» dalla ISO live su un disco vuoto da 4 GB (tastiera via QMP), poi avvio
# UEFI dal disco installato. Requisiti: qemu-system-x86, ovmf. Prima scripts/mkiso.sh.
set -uo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"
D=build/install-disk.img S=build/screens-install
rm -f "$D"; truncate -s 4G "$D"; mkdir -p "$S"
QEMU_DRIVES="-cdrom build/haikuos.iso -drive file=$D,format=raw,if=ide,index=0,media=disk" \
python3 scripts/qemu-ui.py build/install.log wait:"installazione aperta" sleep:2 shot:$S/1-benvenuto.ppm \
    key:ret sleep:1 key:down sleep:1 shot:$S/2-disco.ppm key:ret sleep:1 shot:$S/3-schema.ppm \
    key:ret sleep:1 type:ivan key:tab type:segreta key:tab type:segreta sleep:1 shot:$S/4-tu.ppm key:ret sleep:1 shot:$S/5-conferma.ppm \
    key:ret wait:"installazione: fatto" sleep:1 shot:$S/6-fatto.ppm || { tail -20 build/install.log; exit 1; }
cp /usr/share/OVMF/OVMF_VARS_4M.fd build/install-vars.fd
timeout 60 qemu-system-x86_64 -machine q35 -m 512M -display none -no-reboot \
    -drive if=pflash,format=raw,readonly=on,file=/usr/share/OVMF/OVMF_CODE_4M.fd \
    -drive if=pflash,format=raw,file=build/install-vars.fd \
    -drive file="$D",format=raw -serial file:build/install-boot.log >/dev/null 2>&1
fail=0
grep -qa "HaikuOS 0.1" build/install-boot.log && echo "OK    disco installato avviato (UEFI)" || { echo "FALLITO avvio dal disco"; fail=1; }
grep -qa "installazione aperta" build/install-boot.log && { echo "FALLITO installazione riproposta dal disco"; fail=1; } || echo "OK    dal disco niente installazione"
grep -qa "utenti caricati da /Library/Accounts" build/install-boot.log && echo "OK    utente creato dall'installer letto al primo avvio" || { echo "FALLITO utente non letto"; fail=1; }
# Avvio BIOS (SeaBIOS) dal disco installato: MBR + nucleo GRUB nella partizione «BIOS boot».
timeout 60 qemu-system-x86_64 -m 512M -display none -no-reboot -drive file="$D",format=raw -serial file:build/install-bios.log >/dev/null 2>&1
grep -qa "HaikuOS 0.1" build/install-bios.log && echo "OK    disco installato avviato (BIOS)" || { echo "FALLITO avvio BIOS dal disco"; fail=1; }
# Secure Boot sul disco installato: GRUB firmato dal firmware, file verificati da GRUB (.sig).
CODE=/usr/share/OVMF/OVMF_CODE_4M.secboot.fd G=6863b2c2-1d4e-4b4f-9a52-61a1c0ee5b07
if virt-fw-vars -i /usr/share/OVMF/OVMF_VARS_4M.fd -o build/sb/vars.fd --secure-boot \
    --set-pk $G build/sb/db.crt --add-kek $G build/sb/db.crt --add-db $G build/sb/db.crt >/dev/null 2>&1; then
    boot() { rm -f build/sb-inst.log; cp build/sb/vars.fd build/sb/vars-run.fd
        timeout 60 qemu-system-x86_64 -machine q35,smm=on -m 512M -display none -no-reboot \
            -global driver=cfi.pflash01,property=secure,value=on \
            -drive if=pflash,format=raw,unit=0,readonly=on,file=$CODE -drive if=pflash,format=raw,unit=1,file=build/sb/vars-run.fd \
            -drive file="$D",format=raw -serial file:build/sb-inst.log >/dev/null 2>&1; }
    boot
    grep -qa "HaikuOS 0.1" build/sb-inst.log && echo "OK    disco installato avviato con Secure Boot" || { echo "FALLITO Secure Boot dal disco"; fail=1; }
    # Un kernel alterato nello slot A: GRUB deve rifiutarlo (firma GPG).
    A=$(( $(sgdisk -i3 "$D" | awk '/First sector/{print $3}') * 512 ))
    head -c 4096 /dev/urandom > build/sb/bad.bin
    MTOOLS_SKIP_CHECK=1 mcopy -o -i "$D@@$A" build/sb/bad.bin ::/boot/kernel.bin
    boot
    grep -qa "HaikuOS 0.1" build/sb-inst.log && { echo "FALLITO kernel alterato avviato"; fail=1; } || echo "OK    kernel alterato rifiutato da GRUB"
else
    echo "salto Secure Boot: manca virt-fw-vars (pip install virt-firmware)"
fi
[ -n "${KEEP:-}" ] || rm -f "$D"
rm -f build/install-vars.fd build/sb/vars-run.fd build/sb/bad.bin
exit $fail
