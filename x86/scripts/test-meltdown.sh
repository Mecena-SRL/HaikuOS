#!/usr/bin/env bash
# Le stesse prove, ma su una CPU Intel vulnerabile a Meltdown: il kernel sta fuori dalle tabelle delle app
# (x86/kernel/src/kpti.rs). Uso: test-meltdown.sh [script di prova ...]; da solo: memoria, avvio.
# QEMU non riproduce la falla: qui si prova che il sistema funziona e che le tabelle sono vuote.
set -uo pipefail
cd "$(dirname "$0")/.."
real=$(command -v qemu-system-x86_64) || { echo "manca qemu-system-x86_64"; exit 1; }
shim=$(mktemp -d)
trap 'rm -rf "$shim"' EXIT
printf '#!/bin/sh\nexec "%s" -cpu "${HAIKU_CPU:-qemu64,vendor=GenuineIntel}" "$@"\n' "$real" > "$shim/qemu-system-x86_64"
chmod +x "$shim/qemu-system-x86_64"
fail=0
[ $# -gt 0 ] || set -- test-memoria.sh test-qemu.sh
for t in "$@"; do
  PATH="$shim:$PATH" "./scripts/$t" || { echo "FALLITO $t su CPU vulnerabile"; fail=1; }
done
check() { if grep -aqF "$1" "$2"; then echo "OK    $1"; else echo "FALLITO $1 ($2)"; fail=1; fi; }
if [ -f build/serial.log ] && [[ " $* " == *" test-qemu.sh "* ]]; then
  check "[ok] Meltdown: CPU vulnerabile, kernel fuori dalle tabelle delle app" build/serial.log
  check "[ok] tabelle di un'app:" build/serial.log
fi
exit $fail
