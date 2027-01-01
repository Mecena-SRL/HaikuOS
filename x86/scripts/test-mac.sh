#!/usr/bin/env bash
# I controller dei Mac con build/haikuos.img: l'SMC di QEMU (porte, dichiarato in ACPI) e un gmux
# dichiarato ma assente. Ventole, sensori, SMC in memoria e gmux veri sono nei test di `applehw/`.
set -uo pipefail
cd "$(dirname "$0")/.."
command -v iasl >/dev/null || { echo "serve iasl (acpica-tools)"; exit 2; }
T=$(mktemp -d build/mac.XXXX); trap 'rm -rf "$T"' EXIT
iasl -p "$T/ssdt" scripts/mac.asl >"$T/iasl.log" 2>&1 || { cat "$T/iasl.log"; exit 2; }
one() { # nome, opzioni
  local n=$1 log=build/mac-$1.log; shift; rm -f "$log"
  timeout 100 qemu-system-x86_64 -snapshot -drive file=build/haikuos.img,format=raw,if=ide,index=0,media=disk -m 512M \
    -display none -device VGA,vgamem_mb=64 -no-reboot -serial file:"$log" "$@" >"$T/$n.err" 2>&1 &
  local pid=$!
  for _ in $(seq 1 900); do grep -qE "framebuffer VBE con desktop|^\[PANIC" "$log" 2>/dev/null && break; kill -0 $pid 2>/dev/null || break; sleep 0.1; done
  sleep 1; kill $pid 2>/dev/null; wait $pid 2>/dev/null
}
one con -device isa-applesmc -acpitable file="$T/ssdt.aml" & one senza & wait
fail=0
c() { if grep -qaE "$2" build/mac-$1.log; then echo "OK    $1: $3"; else echo "FALLITO $1: $3"; fail=1; fi; }
no() { if grep -qaE "$2" build/mac-$1.log; then echo "FALLITO $1: $3"; fail=1; else echo "OK    $1: $3"; fi; }
for n in con senza; do c $n "framebuffer VBE con desktop" "avviato"; no $n "\[PANIC|\[ECCEZIONE" "nessun guasto"; done
c con '^\[ok\] Mac: SMC 1\.13f \(porte\), ventole 0, sensori 0' "l'SMC risponde; le chiavi che gli mancano non bloccano"
no con "gmux" "un gmux dichiarato ma assente non si usa"
no senza "Mac:" "senza tabelle non si cerca"
exit $fail
