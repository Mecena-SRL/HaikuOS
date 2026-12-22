#!/usr/bin/env bash
# Programmi Windows veri nel kernel vero, in QEMU (docs/compat-layer.md §0.1). Non stanno nel repo: li dà chi prova.
# Uso: test-win.sh CARTELLA   (con a.exe, b.exe, c.exe, dati e righe: un comando per riga, `~` per lo spazio)
set -uo pipefail
cd "$(dirname "$0")/.."
da=$(realpath "$1"); d=$PWD/build/win-prova; rm -rf "$d"; mkdir -p "$d"
cp "$da/dati" "$da/righe" "$d"; for x in a b c; do gzip -9c "$da/$x.exe" > "$d/$x.exe.gz"; done
WIN_PROVA=$d KERNEL_FEATURES=win-test bash scripts/build.sh >build/win-build.log 2>&1 || { tail -20 build/win-build.log; echo "FALLITO build"; exit 1; }
log=build/win.log; rm -f $log
timeout "${2:-150}" qemu-system-x86_64 -snapshot -drive file=build/haikuos.img,format=raw,if=ide -m 1024M -display none -no-reboot \
  -vga none -device virtio-gpu-pci -serial file:$log >/dev/null 2>&1 &
pid=$!
for _ in $(seq 1 240); do grep -qF -e "[win] fine" -e "[PANIC]" -e "[ECCEZIONE]" $log 2>/dev/null && break; kill -0 $pid 2>/dev/null || break; sleep 0.5; done
kill $pid 2>/dev/null; wait $pid 2>/dev/null
sed -n '/^###/,$p' $log; grep -qF "[win] fine, pagine perse 0" $log && ! grep -qE "PANIC|ECCEZIONE" $log
