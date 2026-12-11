#!/usr/bin/env bash
# Batteria ACPI: SSDT finta (bat-ssdt.asl, serve iasl) aggiunta a QEMU con -acpitable; il kernel
# deve leggere 50% in scarica e l'alimentatore staccato (pc, q35). Kernel con prova-spegni: si chiude da solo.
set -uo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"
iasl -p build/bat-ssdt scripts/bat-ssdt.asl >/dev/null || exit 1
KERNEL_FEATURES=prova-spegni bash scripts/build.sh >/dev/null 2>&1 || exit 1
fail=0
for m in pc q35; do
  rm -f build/bat.log
  timeout 120 qemu-system-x86_64 -M $m -m 128M -display none -device VGA,vgamem_mb=64 -no-reboot \
    -drive file=build/haikuos.img,format=raw,index=0,media=disk -serial file:build/bat.log \
    -acpitable file=build/bat-ssdt.aml
  if grep -qaF "[ok] batteria: 50%, in scarica" build/bat.log && grep -qaF "[ok] alimentatore scollegato" build/bat.log
  then echo "OK    batteria ACPI ($m)"; else echo "FALLITO batteria ACPI ($m)"; grep -a "batteria\|alimentatore" build/bat.log; fail=1; fi
done
# Senza SSDT: nessuna batteria, nessuna riga.
rm -f build/bat.log
timeout 120 qemu-system-x86_64 -m 128M -display none -device VGA,vgamem_mb=64 -no-reboot \
  -drive file=build/haikuos.img,format=raw,index=0,media=disk -serial file:build/bat.log
if grep -qaF "[acpi] spegnimento S5" build/bat.log && ! grep -qaF "batteria" build/bat.log
then echo "OK    nessuna batteria senza SSDT"; else echo "FALLITO nessuna batteria senza SSDT"; fail=1; fi
bash scripts/build.sh >/dev/null 2>&1   # ripristina il kernel normale
exit $fail
