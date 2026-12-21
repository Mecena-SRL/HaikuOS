#!/usr/bin/env bash
# Spegnimento ACPI (S5): kernel con prova-spegni, QEMU deve chiudersi da solo (pc, q35, UEFI).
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
# UEFI (OVMF): la RSDP arriva dal loader (tag Multiboot2 14/15).
KERNEL_FEATURES=prova-spegni bash scripts/mkiso.sh >/dev/null 2>&1 || exit 1
rm -f build/off.log
timeout 120 qemu-system-x86_64 -bios /usr/share/ovmf/OVMF.fd -cdrom build/haikuos.iso -m 512M \
  -display none -no-reboot -serial file:build/off.log
rc=$?
if [ $rc -ne 124 ] && grep -qaF "[acpi] spegnimento S5" build/off.log && ! grep -qaF "[ERRORE] spegnimento" build/off.log
then echo "OK    spegnimento ACPI (UEFI)"; else echo "FALLITO spegnimento ACPI (UEFI, uscita $rc)"; fail=1; fi
bash scripts/build.sh >/dev/null   # ripristina il kernel normale (la ISO resta di prova)
exit $fail
