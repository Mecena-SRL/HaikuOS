#!/usr/bin/env bash
# Avvia HaikuOS in QEMU con finestra e seriale nel terminale.
# Con 512 MB parte la scrivania configurata (haiku-desk); CLASSICA=1 usa 128 MB e la scrivania classica.
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"
MEM=512M
[ "${CLASSICA:-0}" = 1 ] && MEM=128M
KVM=""
[ -e /dev/kvm ] && KVM="-enable-kvm"
qemu-system-x86_64 $KVM \
  -drive file=build/haikuos.img,format=raw,if=ide,index=0,media=disk \
  -m "$MEM" -device VGA,vgamem_mb=16 -no-reboot -serial stdio
