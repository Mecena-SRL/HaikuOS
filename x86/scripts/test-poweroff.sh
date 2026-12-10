#!/usr/bin/env bash
# Spegnimento ACPI (S5): kernel con prova-spegni, QEMU deve chiudersi da solo (pc e q35).
set -uo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"
KERNEL_FEATURES=prova-spegni bash scripts/build.sh >/dev/null || exit 1
fail=0
for m in pc q35; do
  rm -f build/off.log
  timeout 120 qemu-system-x86_64 -M $m -m 128M -display none -device VGA,vgamem_mb=64 -no-reboot \
    -drive file=build/haikuos.img,format=raw,index=0,media=disk -serial file:build/off.log
  rc=$?
  if [ $rc -ne 124 ] && grep -qF "[acpi] spegnimento S5" build/off.log && ! grep -qF "[ERRORE] spegnimento" build/off.log
  then echo "OK    spegnimento ACPI ($m)"; else echo "FALLITO spegnimento ACPI ($m, uscita $rc)"; fail=1; fi
done
bash scripts/build.sh >/dev/null   # ripristina il kernel normale
exit $fail
