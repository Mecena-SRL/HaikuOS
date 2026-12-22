#!/usr/bin/env bash
# Avvisi tra core della memoria unificata (kernel/src/unimem.rs): con `prova-nmi` ogni core avvisa tutti gli
# altri senza sosta, col timer acceso sul core 0. Un core che non risponde entro 2 s ferma il kernel.
# KEEP=1: lascia l'immagine di prova invece di rifare quella normale.
set -uo pipefail
cd "$(dirname "$0")/.."
KERNEL_FEATURES=prova-nmi bash scripts/build.sh >/dev/null 2>&1 || { echo "FALLITO build"; exit 1; }
f=0
for n in 4 6 24 64; do
  log=build/nmi-$n.log; rm -f "$log"
  timeout 300 qemu-system-x86_64 -snapshot -drive file=build/haikuos.img,format=raw -m 512M -smp $n -cpu EPYC-Genoa -display none -no-reboot -serial "file:$log" &
  q=$!
  while kill -0 $q 2>/dev/null; do
    grep -qaE "PANIC|ECCEZIONE" "$log" 2>/dev/null && break
    [ "$(grep -ac "avvisi tra core:" "$log" 2>/dev/null)" = 10 ] && break
    sleep 0.5
  done
  kill $q 2>/dev/null; wait $q 2>/dev/null
  if [ "$(grep -ac "avvisi tra core:" "$log")" = 10 ] && ! grep -aE "PANIC|ECCEZIONE" "$log"; then
    echo "OK    avvisi tra $n core: $(sed -n 's/.*avvisi tra core: \([0-9]*\) in.*/\1/p' "$log" | awk '{s+=$1} END {print s}'), nessuno perso"
  else echo "FALLITO avvisi tra $n core"; f=1; fi
done
[ -n "${KEEP:-}" ] || bash scripts/build.sh >/dev/null 2>&1
exit $f
