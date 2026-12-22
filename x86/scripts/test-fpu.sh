#!/usr/bin/env bash
# Registri vettoriali (kernel/src/fpu.rs): con `prova-fpu` ogni ingresso del kernel li sporca dopo averli salvati;
# eccezioni, timer, app isolate, un programma Linux e uno Windows devono ritrovare i loro. Una CPU con SSE2 e basta
# (`fxsave`), una con AVX (`xsave`) e una vulnerabile a Meltdown (altri ingressi, kernel/src/kpti.rs), insieme.
# KEEP=1: lascia l'immagine di prova invece di rifare quella normale.
set -uo pipefail
cd "$(dirname "$0")/.."
KERNEL_FEATURES=prova-fpu bash scripts/build.sh >/dev/null 2>&1 || { echo "FALLITO build"; exit 1; }
prova() { # nome, CPU, registri, altra riga attesa
  local log=build/fpu-$1.log; rm -f "$log"
  timeout 90 qemu-system-x86_64 -snapshot -drive file=build/haikuos.img,format=raw -m 512M -smp 3 -cpu "$2" -display none -no-reboot -serial "file:$log" &
  local q=$!
  for _ in $(seq 160); do grep -qaE "\[desk\] sfondo|ECCEZIONE|PANIC" "$log" 2>/dev/null && break; sleep 0.5; done
  kill $q; wait $q 2>/dev/null
  local ok=1
  for r in "[ok] IDT" "[ok] registri vettoriali $3" "$4" "[ok] prelazione: 2 app" "[ok] prelazione tra core" "registri vettoriali, memoria copiata" "[ok] app sicure in ring 3" "[desk] sfondo"; do
    grep -qaF "$r" "$log" || { echo "manca: $r"; ok=0; }
  done
  grep -aiE "\[errore\]|ECCEZIONE|PANIC" "$log" && ok=0
  [ $ok = 1 ] && echo "OK    registri vettoriali su $1 ($3)" || { echo "FALLITO registri vettoriali su $1"; return 1; }
}
prova vecchio qemu64 SSE "[ok]" & a=$!
prova moderno max AVX "[ok]" & b=$!
prova meltdown max,vendor=GenuineIntel AVX "kernel fuori dalle tabelle delle app" & c=$!
f=0; for p in $a $b $c; do wait $p || f=1; done
[ -n "${KEEP:-}" ] || bash scripts/build.sh >/dev/null 2>&1
exit $f
