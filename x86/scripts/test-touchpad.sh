#!/usr/bin/env bash
# Touchpad I2C-HID dichiarati in ACPI, con build/haikuos.img e una SSDT in più (scripts/touchpad.asl):
# si controlla che il kernel li trovi, scarti quelli assenti e vada avanti se il controller non c'è.
# QEMU non ha un controller DesignWare su x86: bus, protocollo e gesti sono nei test di `i2chid/` e `touch/`.
set -uo pipefail
cd "$(dirname "$0")/.."
command -v iasl >/dev/null || { echo "serve iasl (acpica-tools)"; exit 2; }
T=$(mktemp -d build/touchpad.XXXX); trap 'rm -rf "$T"' EXIT
iasl -p "$T/ssdt" scripts/touchpad.asl >"$T/iasl.log" 2>&1 || { cat "$T/iasl.log"; exit 2; }
one() { # nome, opzioni
  local n=$1 log=build/touchpad-$1.log; shift; rm -f "$log"
  timeout 100 qemu-system-x86_64 -snapshot -drive file=build/haikuos.img,format=raw,if=ide,index=0,media=disk -m 512M \
    -display none -device VGA,vgamem_mb=64 -no-reboot -serial file:"$log" "$@" >"$T/$n.err" 2>&1 &
  local pid=$!
  for _ in $(seq 1 900); do grep -qE "framebuffer VBE con desktop|^\[PANIC" "$log" 2>/dev/null && break; kill -0 $pid 2>/dev/null || break; sleep 0.1; done
  sleep 1; kill $pid 2>/dev/null; wait $pid 2>/dev/null
}
one con -acpitable file="$T/ssdt.aml" & one senza & wait
fail=0
c() { if grep -qaE "$2" build/touchpad-$1.log; then echo "OK    $1: $3"; else echo "FALLITO $1: $3"; fail=1; fi; }
no() { if grep -qaE "$2" build/touchpad-$1.log; then echo "FALLITO $1: $3"; fail=1; else echo "OK    $1: $3"; fi; }
for n in con senza; do c $n "framebuffer VBE con desktop" "avviato"; no $n "\[PANIC|\[ECCEZIONE" "nessun guasto"; done
c con '^\[i2c-hid\] \\_SB\.HI2C\.TPD0: non è un controller DesignWare' "controller AMD dichiarato, registri di qualcos'altro"
c con '^\[i2c-hid\] \\_SB\.HI2P\.TPD0: controller PCI 0:15\.1 assente o non Intel' "controller Intel dichiarato su un PCI vuoto"
no con "TPDX" "un touchpad assente (_STA) non dà avvisi"
no senza "i2c-hid" "senza tabelle non si cerca"
exit $fail
