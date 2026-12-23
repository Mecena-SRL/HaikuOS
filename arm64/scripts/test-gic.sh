#!/usr/bin/env bash
# Controller degli interrupt ARM64 dal device tree, in QEMU virt: GICv2, GICv3, GICv3 partendo da EL2, GICv4.
# In ognuno: seriale, timer su ogni core, prelazione delle app in EL0.
set -uo pipefail
cd "$(dirname "$0")/.."
cargo build --release || exit 1
fail=0
one() { # nome, versione attesa, opzioni della macchina
  local log=build-gic-$1.log; rm -f "$log"
  (sleep 3; printf 'K'; sleep 9) | timeout 14 qemu-system-aarch64 -M virt,$3 -cpu max -smp 4 -m 256M -nographic \
    -kernel target/aarch64-unknown-none/release/haiku-arm64 >"$log" 2>&1
  for pat in "\[ok\] scheda: .*, $2 a " "RX:K" "timer con interrupt: 3 tick" "core attivi: 4" "prelazione in EL0: 2 app infinite" "app infinita fermata alla chiusura" "scheduler: 3 core pesanti"; do
    if grep -qE "$pat" "$log" <(perl -0pe 's/RX:K\r*\n//' "$log"); then echo "OK    $1: $pat"; else echo "FALLITO $1: $pat"; fail=1; fi
  done
  if grep -qE "ERRORE|ECCEZIONE|PANIC" "$log"; then echo "FALLITO $1: errori nel registro"; fail=1; fi
}
# Due alla volta: di più, sotto emulazione, i tempi non tornano.
fine() { local p; for p in "$@"; do wait "$p" || fail=1; done; }
(one v2 GICv2 gic-version=2; exit $fail) & a=$!
(one v3 GICv3 gic-version=3; exit $fail) & fine $a $!
# Da EL2 con `-cpu max`: anche PAC e registri del GIC vanno concessi a EL1.
(one v3-el2 GICv3 gic-version=3,virtualization=on; exit $fail) & a=$!
(one v4-el2 GICv3 gic-version=4,virtualization=on; exit $fail) & fine $a $!
exit $fail
