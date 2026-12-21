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
rm -f "$D" build/install-vars.fd
fail=0
grep -qa "HaikuOS 0.1" build/install-boot.log && echo "OK    disco installato avviato (UEFI)" || { echo "FALLITO avvio dal disco"; fail=1; }
grep -qa "installazione aperta" build/install-boot.log && { echo "FALLITO installazione riproposta dal disco"; fail=1; } || echo "OK    dal disco niente installazione"
grep -qa "utenti caricati da /Library/Accounts" build/install-boot.log && echo "OK    utente creato dall'installer letto al primo avvio" || { echo "FALLITO utente non letto"; fail=1; }
exit $fail
