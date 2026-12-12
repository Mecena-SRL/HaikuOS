#!/usr/bin/env bash
# install-disk.sh su un disco finto (file + loop), poi avvio UEFI in QEMU dal disco installato.
# Requisiti: quelli di install-disk.sh, sudo, qemu-system-x86, ovmf. Prima scripts/mkiso.sh.
set -uo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"
IMG=build/disk-test.img; rm -f "$IMG" build/disk.log; truncate -s 512M "$IMG"
L=$(sudo losetup -fP --show "$IMG")
echo "$L" | sudo bash scripts/install-disk.sh "$L" --yes | tail -1
sudo losetup -d "$L"
cp /usr/share/OVMF/OVMF_VARS_4M.fd build/disk-vars.fd
timeout 40 qemu-system-x86_64 -machine q35 -m 512M -display none -no-reboot \
    -drive if=pflash,format=raw,readonly=on,file=/usr/share/OVMF/OVMF_CODE_4M.fd \
    -drive if=pflash,format=raw,file=build/disk-vars.fd \
    -drive file="$IMG",format=raw -serial file:build/disk.log >/dev/null 2>&1
rm -f "$IMG" build/disk-vars.fd
grep -qa "HaikuOS 0.1" build/disk.log && echo "OK    disco installato avviato (UEFI)" \
    || { echo "FALLITO disco installato non avviato"; exit 1; }
