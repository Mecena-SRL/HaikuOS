#!/usr/bin/env bash
# Programmi Windows veri nel kernel vero, in QEMU (docs/compat-layer.md §0.1). Non stanno nel repo: li dà chi prova.
# Uso: test-win.sh CARTELLA   (i programmi, i loro file e `righe`: un comando per riga, `~` per lo spazio)
# Anche programmi del Mac: con CPU=max,avx2=off,vaes=off, perché vogliono un processore con SSE4.1 (docs/compat-layer.md §0.4).
# Il kernel di prova si compila una volta (build/win.img, lo stesso di test-win-app.sh): PRONTO=1 lo riusa.
set -uo pipefail
cd "$(dirname "$0")/.."
da=$(realpath "$1"); fuori=(-fw_cfg "name=opt/prova/righe,file=$da/righe")
for x in "$da"/*; do [ -f "$x" ] && [ "${x##*/}" != righe ] && fuori+=(-fw_cfg "name=opt/prova/x/${x##*/},file=$x"); done
. scripts/win-img.sh
log=build/win.log; rm -f $log
timeout "${2:-150}" qemu-system-x86_64 -snapshot -drive file=build/win.img,format=raw,if=ide -m 1024M -cpu "${CPU:-qemu64}" -display none -no-reboot \
  -vga none -device virtio-gpu-pci -serial file:$log "${fuori[@]}" >/dev/null 2>&1 &
pid=$!
for _ in $(seq 1 240); do grep -qF -e "[win] fine" -e "[PANIC]" -e "[ECCEZIONE]" $log 2>/dev/null && break; kill -0 $pid 2>/dev/null || break; sleep 0.5; done
kill $pid 2>/dev/null; wait $pid 2>/dev/null
sed -n '/^###/,$p' $log; grep -qF "[win] fine, pagine perse 0" $log && ! grep -qE "PANIC|ECCEZIONE" $log
