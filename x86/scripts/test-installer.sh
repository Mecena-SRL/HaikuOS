#!/usr/bin/env bash
# «Installa HaikuOS» dalla ISO live su un disco vuoto da 4 GB (tastiera via QMP), poi avvio UEFI e BIOS dal
# disco installato. Intanto la stessa ISO trova un disco pieno di dati, che deve restare com'era. Un controller
# Bluetooth finto prende il suo firmware dalla chiavetta e uno dal disco installato: i firmware ci sono, e interi.
# Requisiti: qemu-system-x86, ovmf, il pacchetto Python `cryptography`; per Secure Boot virt-fw-vars e gdisk. Prima scripts/mkiso.sh.
set -uo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"
D=build/install-disk.img S=build/screens-install
rm -f "$D"; truncate -s 4G "$D"; mkdir -p "$S"
# QEMU finché sulla seriale compare la scrivania pronta (o FINO), al massimo 90 secondi.
run() { local log=$1 p; shift; rm -f "$log"
    qemu-system-x86_64 -m 512M -display none -no-reboot -serial file:"$log" "$@" >/dev/null 2>&1 & p=$!
    for _ in $(seq 90); do grep -qa "${FINO:-scrivania pronta}" "$log" 2>/dev/null && break; sleep 1; done
    kill $p 2>/dev/null; wait $p 2>/dev/null; }
# Un controller Bluetooth finto della marca $1 (`usb-radio-finta.py`), e come attaccarlo.
radio() { local s=build/inst-$1.sock; rm -f $s
    timeout 200 python3 scripts/usb-radio-finta.py $s bt build/install-$1.log build/install-$1.json $1 >build/install-$1.log 2>&1 &
    for _ in $(seq 50); do [ -S $s ] && break; sleep 0.1; done
    BT="-device qemu-xhci,p2=4,p3=4 -chardev socket,id=bt,path=$s -device usb-redir,chardev=bt"; }
radio Intel
head -c 64M /dev/urandom > build/altrui.img; ALTRUI=$(sha256sum < build/altrui.img)
FINO="bluetooth: a0:02" run build/live.log $BT -boot d -cdrom build/haikuos.iso -drive file=build/altrui.img,format=raw,if=ide,index=0 &
QEMU_DRIVES="-cdrom build/haikuos.iso -drive file=$D,format=raw,if=ide,index=0,media=disk" \
python3 scripts/qemu-ui.py build/install.log wait:"installazione aperta" sleep:2 shot:$S/1-benvenuto.ppm \
    key:ret sleep:1 key:down sleep:1 shot:$S/2-disco.ppm key:ret sleep:1 shot:$S/3-schema.ppm \
    key:ret sleep:1 type:ivan key:tab type:segreta key:tab type:segreta sleep:1 shot:$S/4-tu.ppm key:ret sleep:1 shot:$S/5-conferma.ppm \
    key:ret wait:"installazione: fatto" sleep:1 shot:$S/6-fatto.ppm || { tail -20 build/install.log; exit 1; }
cp /usr/share/OVMF/OVMF_VARS_4M.fd build/install-vars.fd
radio Realtek
FINO="bluetooth: a0:02" run build/install-boot.log $BT -machine q35 -drive if=pflash,format=raw,readonly=on,file=/usr/share/OVMF/OVMF_CODE_4M.fd \
    -drive if=pflash,format=raw,file=build/install-vars.fd -drive file="$D",format=raw,snapshot=on &
# BIOS (SeaBIOS), disco IDE: MBR + nucleo GRUB nella partizione «BIOS boot».
run build/install-bios.log -drive file="$D",format=raw,snapshot=on &
wait
fail=0
grep -qa "installazione aperta" build/live.log && [ "$(sha256sum < build/altrui.img)" = "$ALTRUI" ] \
    && echo "OK    chiavetta: disco altrui intatto" || { echo "FALLITO chiavetta: disco altrui"; fail=1; }
for m in "live:ibt-20-1-3.sfi:dalla chiavetta" "install-boot:rtl8761bu_fw.bin:dal disco installato"; do
    IFS=: read -r L f da <<< "$m"
    grep -qa "bluetooth: firmware $f" build/$L.log && echo "OK    firmware del Bluetooth $da" || { echo "FALLITO firmware del Bluetooth $da"; fail=1; }
done
for m in boot:UEFI bios:BIOS; do
    L=build/install-${m%:*}.log M=${m#*:}
    grep -qa "scrivania pronta" $L && echo "OK    disco installato avviato ($M)" || { echo "FALLITO avvio dal disco ($M)"; fail=1; }
    grep -qa "installazione aperta" $L && { echo "FALLITO installazione riproposta dal disco ($M)"; fail=1; } || echo "OK    dal disco niente installazione ($M)"
    grep -qa "utenti caricati da /Library/Accounts" $L && echo "OK    utente creato dall'installer letto al primo avvio ($M)" || { echo "FALLITO utente non letto ($M)"; fail=1; }
done
# Secure Boot sul disco installato: GRUB firmato dal firmware, file verificati da GRUB (.sig).
CODE=/usr/share/OVMF/OVMF_CODE_4M.secboot.fd G=6863b2c2-1d4e-4b4f-9a52-61a1c0ee5b07
if virt-fw-vars -i /usr/share/OVMF/OVMF_VARS_4M.fd -o build/sb/vars.fd --secure-boot \
    --set-pk $G build/sb/db.crt --add-kek $G build/sb/db.crt --add-db $G build/sb/db.crt >/dev/null 2>&1; then
    boot() { cp build/sb/vars.fd build/sb/vars-run.fd
        FINO='HaikuOS 0.1\|signature' run build/sb-inst.log -machine q35,smm=on -global driver=cfi.pflash01,property=secure,value=on \
            -drive if=pflash,format=raw,unit=0,readonly=on,file=$CODE -drive if=pflash,format=raw,unit=1,file=build/sb/vars-run.fd \
            -drive file="$D",format=raw; }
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
rm -f build/inst-*.sock build/install-*.json build/install-vars.fd build/altrui.img build/sb/vars-run.fd build/sb/bad.bin
exit $fail
