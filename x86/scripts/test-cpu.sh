#!/usr/bin/env bash
# Microkernel CPU (docs/cpu-microkernel.md) in QEMU: produttori diversi, uno, due e quattro
# processori, NUMA da SRAT/SLIT. In ogni avvio: ogni core risponde da sé, un microkernel per
# pacchetto dietro il canale mk, la federazione mette i lavori pesanti su pacchetti diversi e li
# calcola sui core scelti, l'uso arriva al monolite, un pacchetto guasto non perde lavori.
# Richiede build/haikuos.img (scripts/build.sh).
set -uo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"
fail=0

boot() { # $1 = nome, poi gli argomenti di QEMU
  local name=$1 log=build/cpu-$1.log
  shift
  rm -f "$log"
  timeout 90 qemu-system-x86_64 "$@" -drive file=build/haikuos.img,format=raw,if=ide,snapshot=on \
    -display none -device VGA,vgamem_mb=64 -no-reboot -serial file:"$log" >/dev/null 2>&1 &
  local pid=$!
  # Il primo fotogramma arriva dopo tutte le prove d'avvio.
  while kill -0 "$pid" 2>/dev/null && ! grep -qsF "[desk] fotogramma" "$log"; do sleep 0.5; done
  kill "$pid" 2>/dev/null
  wait "$pid" 2>/dev/null
  echo "--- $name ---"
  grep -F "[cpu]" "$log"
}

check() { # $1 = nome, $2 = riga attesa (regex estesa)
  if grep -qE "$2" "build/cpu-$1.log"; then echo "OK    $2"; else echo "FALLITO $2"; fail=1; fi
}

common() { # $1 = nome, $2 = thread minimi al lavoro (2): righe che ogni avvio deve avere
  check "$1" "\[cpu\] ok: [0-9]+ lavori pesanti su [0-9]+ pacchett[oi], calcolati sui core scelti"
  check "$1" "\[cpu\] ok: monolite informato, [0-9]+ thread in uso"
  check "$1" "\[cpu\] ok: lavori chiusi, risorse libere"
  check "$1" "\[cpu\] scheduler delle app: [0-9]+ core per le app, scelti dalla federazione"
  check "$1" "\[cpu\] app 1: core( [0-9]+)+, processori [0-9]+"
  check "$1" "\[ok\] app a piu' thread in "
  check "$1" "\[ok\] scheduler: "
  check "$1" "\[cpu\] ok: organizzatore, 4 thread in corso"
  if [ "$(grep -cE "^\[cpu\] pacchetto [0-9]" "build/cpu-$1.log")" -ge 2 ]; then
    check "$1" "ok: app isolata della scrivania sul core [1-9][0-9]*, ferma lascia il core; processore [0-3] guasto, riprende sul core [1-9][0-9]*"
  else
    check "$1" "ok: app isolata della scrivania sul core [0-9]+, ferma lascia il core"
  fi
  check "$1" "\[cpu\] ok: thread chiesti da un'app: [${2:-2}-4] hanno lavorato, .*chiusi con lei"
  if grep -qF "[cpu] ERRORE" "build/cpu-$1.log"; then echo "FALLITO $1: [cpu] ERRORE"; fail=1; fi
}

numa=(-m 1G -object memory-backend-ram,id=m0,size=512M -object memory-backend-ram,id=m1,size=512M
  -numa node,nodeid=0,cpus=0-3,memdev=m0 -numa node,nodeid=1,cpus=4-7,memdev=m1 -numa dist,src=0,dst=1,val=21)

# 1. Intel Xeon, due socket con SMT, due nodi NUMA con distanza 21.
boot xeon2 -cpu Skylake-Server -smp 8,sockets=2,cores=2,threads=2 "${numa[@]}"
check xeon2 "\[cpu\] Intel famiglia 0x6 modello 0x55 \(SKYLAKE_X\)"
check xeon2 "\[cpu\] istruzioni: x86-64-v3, [0-9]+ funzioni, [0-9] core hanno risposto"
check xeon2 "\[cpu\] 2 pacchetti, 8 CPU logiche, 4 core fisici, nodi NUMA 2, istruzioni uguali"
check xeon2 "\[cpu\] pacchetto 1: 4 logiche, 2 core, nodo 1, 512 MB"
check xeon2 "\[cpu\] distanza NUMA 0-1: 21 \(SRAT e SLIT\)"
check xeon2 "\[cpu\] ok: 2 lavori pesanti su 2 pacchetti"
check xeon2 "\[cpu\] ok: pacchetto [01] guasto, 1 lavori ripartiti sugli altri"
check xeon2 "\[ok\] quote elastiche: app su 4 core, ristretta a 1, riallargata a 4"
check xeon2 "\[cpu\] scheduler delle app: 6 core per le app"
check xeon2 "organizzatore, .*processore [0-3] guasto, liberato in [0-9]+ ms e thread ripresi sugli altri; ripartito, carico diviso di nuovo"
common xeon2

# 2. AMD EPYC Zen 4, due socket senza SMT (nessuna SRAT: nodo = pacchetto).
boot epyc2 -cpu EPYC-Genoa -smp 8,sockets=2,cores=4,threads=1 -m 512M
check epyc2 "\[cpu\] AMD famiglia 0x19 modello 0x11 Zen 4"
check epyc2 "\[cpu\] 2 pacchetti, 8 CPU logiche, 8 core fisici, nodi NUMA 2"
check epyc2 "\[cpu\] ok: 4 lavori pesanti su 2 pacchetti"
check epyc2 "\[cpu\] ok: pacchetto [01] guasto"
check epyc2 "\[cpu\] scheduler delle app: 6 core per le app"
check epyc2 "organizzatore, .*processore [0-3] guasto, liberato in [0-9]+ ms e thread ripresi sugli altri; ripartito, carico diviso di nuovo"
common epyc2

# 3. Hygon Dhyana (Zen 1 cinese), due socket con SMT.
boot dhyana2 -cpu Dhyana -smp 8,sockets=2,cores=2,threads=2 -m 512M
check dhyana2 "\[cpu\] Hygon famiglia 0x18 modello 0x0 Zen 1"
check dhyana2 "\[cpu\] 2 pacchetti, 8 CPU logiche, 4 core fisici"
check dhyana2 "\[cpu\] scheduler delle app: 6 core per le app"
check dhyana2 "organizzatore, .*processore [0-3] guasto, liberato in [0-9]+ ms e thread ripresi sugli altri; ripartito, carico diviso di nuovo"
common dhyana2

# 4. Intel Granite Rapids, quattro socket.
boot gnr4 -cpu GraniteRapids -smp 8,sockets=4,cores=2,threads=1 -m 512M
check gnr4 "\[cpu\] Intel famiglia 0x6 modello 0xad \(GRANITERAPIDS_X\)"
check gnr4 "\[cpu\] 4 pacchetti, 8 CPU logiche, 8 core fisici, nodi NUMA 4"
check gnr4 "\[cpu\] ok: 4 lavori pesanti su [34] pacchetti"
check gnr4 "\[cpu\] ok: pacchetto [0-3] guasto, [12] lavori ripartiti sugli altri"
check gnr4 "\[cpu\] scheduler delle app: 6 core per le app"
check gnr4 "organizzatore, .*processore [0-3] guasto, liberato in [0-9]+ ms e thread ripresi sugli altri; ripartito, carico diviso di nuovo"
common gnr4

# 5. CPU minima (qemu64, x86-64-v1), un processore: niente guasto da provare.
boot base1 -cpu qemu64 -smp 4 -m 512M
check base1 "\[cpu\] istruzioni: x86-64-v1"
check base1 "\[cpu\] 1 pacchetto, 4 CPU logiche, 4 core fisici, nodi NUMA 1"
check base1 "\[cpu\] scheduler delle app: 3 core per le app"
check base1 "organizzatore, 4 thread in corso \([0-9]+ spostamenti, [1-9][0-9]* turni\)" # 4 thread, 3 core
common base1

# 6. Un core solo: sistema e app a turno, e nessuna prova d'avvio si lamenta.
boot uno -cpu qemu64 -smp 1 -m 512M
check uno "\[cpu\] 1 pacchetto, 1 CPU logiche, 1 core fisici, nodi NUMA 1"
check uno "\[cpu\] scheduler delle app: 1 core per le app"
check uno "\[ok\] app da file ELF"
check uno "\[ok\] superficie di pixel"
common uno 1
if grep -aE "ERRORE|PANIC" build/cpu-uno.log; then echo "FALLITO uno: errori all'avvio"; fail=1; fi

# 7. Server da 64 CPU logiche su due socket: il massimo del kernel, con tutte al lavoro.
boot genoa64 -cpu EPYC-Genoa -smp 64,sockets=2,cores=16,threads=2 -m 1G
check genoa64 "\[cpu\] istruzioni: x86-64-v3, [0-9]+ funzioni, 63 core hanno risposto"
check genoa64 "\[cpu\] 2 pacchetti, 64 CPU logiche, 32 core fisici, nodi NUMA 2, istruzioni uguali"
check genoa64 "\[cpu\] scheduler delle app: 60 core per le app"
check genoa64 "\[memoria\] prova: 64 core"
check genoa64 "organizzatore, .*processore [0-3] guasto, liberato in [0-9]+ ms e thread ripresi sugli altri; ripartito"
common genoa64
if grep -aE "ERRORE|PANIC" build/cpu-genoa64.log; then echo "FALLITO genoa64: errori all'avvio"; fail=1; fi

# 8. Più CPU di quante il kernel ne usi (96), con Meltdown: le altre restano spente, il resto va.
boot tante96 -cpu SandyBridge -smp 96,sockets=2,cores=24,threads=2 -m 1G
check tante96 "\[cpu\] istruzioni: .* 63 core hanno risposto"
check tante96 "\[ok\] Meltdown: CPU vulnerabile, kernel fuori dalle tabelle delle app"
check tante96 "\[ok\] tabelle di un'app: "
common tante96
if grep -aE "ERRORE|PANIC" build/cpu-tante96.log; then echo "FALLITO tante96: errori all'avvio"; fail=1; fi
exit $fail
