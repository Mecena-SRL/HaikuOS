#!/usr/bin/env bash
# Memoria unificata nel kernel (docs/fusion-memory.md, sezione 7) in QEMU, quattro macchine insieme:
#   poca   128 MB, 4 core, disco di scambio NVMe, scheda che non dichiara la VRAM
#   scri   512 MB, 4 core, VRAM libera, file system: due avvii, i profili imparati restano
#   tanta  6 GB: la RAM oltre 4 GB si usa
#   sola   512 MB, 1 core, scheda che non dichiara la VRAM (come una GPU vera), niente disco
# Sul disco di scambio si scrive solo nell'area marcata, e solo pagine cifrate.
# Richiede build/haikuos.img (scripts/build.sh). Circa un minuto.
set -uo pipefail
cd "$(dirname "$0")/.."
B=build
rm -f $B/mm-*
# 1 MB prima dell'area e il resto pieno di dati "dell'utente": non devono cambiare.
head -c 65M /dev/urandom > $B/mm-swap.img
python3 scripts/blk-area.py --scambio $B/mm-swap.img 2048 65536
truncate -s 64M $B/mm-dati.img
outside() { { head -c 1M $B/mm-swap.img; tail -c +$((33*1048576 + 1)) $B/mm-swap.img; } | sha256sum; }
before="$(outside)"

boot() { # nome, riga da aspettare, opzioni di QEMU
  local n=$1 want=$2; shift 2
  cp $B/haikuos.img $B/mm-$n.img
  timeout 100 qemu-system-x86_64 -drive file=$B/mm-$n.img,format=raw,if=ide,index=0 -display none \
    -no-reboot -serial file:$B/mm-$n.log "$@" >/dev/null 2>&1 &
  local pid=$!
  while kill -0 $pid 2>/dev/null; do
    grep -qaF -e "$want" -e "[ECCEZIONE]" -e "[PANIC]" $B/mm-$n.log 2>/dev/null && break
    sleep 0.5
  done
  sleep 3 # un giro della scrivania: lavoro a riposo e salvataggio dei profili
  kill $pid 2>/dev/null
}
VGA="-device VGA,vgamem_mb=64"
DATI="-drive file=$B/mm-dati.img,format=raw,if=ide,index=1"
boot poca "framebuffer VBE con desktop" -smp 4 -m 128M -vga cirrus \
  -drive file=$B/mm-swap.img,format=raw,if=none,id=nv0 -device nvme,serial=scambio,drive=nv0 &
{ boot scri "scrivania pronta" -smp 4 -m 512M $VGA $DATI; boot scri2 "scrivania pronta" -smp 4 -m 512M $VGA $DATI; } &
boot tanta "scrivania pronta" -smp 2 -m 6G $VGA &
boot sola "scrivania pronta" -smp 1 -m 512M -vga cirrus &
wait

fail=0
check() { if grep -qaE -- "$2" $B/mm-$1.log; then echo "OK    $1: $2"; else echo "FALLITO $1: $2"; fail=1; fi; }
for n in poca scri scri2 tanta; do
  check $n '^\[ok\] memoria unificata: 3 MB in 768 KB'
  # Con 128 MB il kernel non accende le schede.
  [ $n = poca ] || check $n '^\[ok\] schede e memoria unificata, scheda finta: .* copie [1-9]'
  check $n '^\[ok\] app con un quarto della RAM che le serve'
  check $n '^\[ok\] app in ring 3: quote dal monolite'
  check $n '^\[ok\] programma Linux in ring 3, e uno Windows'
  check $n '^\[ok\] programmi Linux e memoria unificata insieme: [1-9]'
done
check poca 'disco di scambio 32 MB'
check poca '^\[memoria\] prova: .* disco [1-9]'
check scri '^\[memoria\] prova: 4 core.* VRAM [1-9]'
check scri2 '^\[ok\] memoria unificata: [1-9][0-9]* profili di programmi ricordati'
check tanta 'memoria unificata: RAM [45][0-9]{3} MB'
check sola '^\[ok\] memoria unificata: 3 MB in RAM'
check sola 'niente VRAM libera'
if grep -aE "ERRORE\] (memoria|schede|app con poca|programm)|parole sbagliate|andata persa|ECCEZIONE|PANIC" $B/mm-*.log; then echo "FALLITO errori nei log"; fail=1; else echo "OK    nessun errore di memoria nei log"; fi
if [ "$before" = "$(outside)" ]; then echo "OK    disco di scambio: fuori dall'area nessun byte cambiato"; else echo "FALLITO scritto fuori dall'area"; fail=1; fi
# Le pagine casuali della prova finiscono sul disco: si cercano in chiaro, dal programma `word`.
python3 - $B/mm-swap.img <<'PY' || fail=1
import sys
M = (1 << 64) - 1
def word(p, w, r):
    x = ((p << 20 | w << 4 | r) * 0x9E3779B97F4A7C15) & M
    return (((x ^ x >> 29) * 0xBF58476D1CE4E5B9) & M) ^ x >> 32
d = open(sys.argv[1], "rb").read()
found = [p for p in range(0, 752, 3) for r in (0, 1) if b"".join(word(p, w, r).to_bytes(8, "little") for w in range(100, 102)) in d]
print("FALLITO pagine in chiaro sul disco: %s" % found[:5] if found else "OK    disco di scambio: nessuna pagina in chiaro")
sys.exit(bool(found))
PY
grep -hE "^\[memoria\] prova" $B/mm-*.log
exit $fail
