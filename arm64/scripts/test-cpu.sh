#!/usr/bin/env bash
# Microkernel CPU su ARM64 (docs/cpu-microkernel.md) in QEMU virt: core diversi (Cortex, Neoverse,
# Fujitsu), uno, due e quattro processori dal device tree (cpu-map), NUMA (numa-node-id). In ogni
# avvio: ogni core risponde da sé, un microkernel per pacchetto dietro il canale mk, la federazione
# mette i lavori pesanti su pacchetti diversi e li calcola sui core scelti, l'uso arriva al
# monolite, un pacchetto guasto non perde lavori.
set -uo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"
cargo build --release || exit 1
fail=0

boot() { # $1 = nome, $2 = CPU, poi gli argomenti di QEMU
  local name=$1 cpu=$2 log=build-cpu-$1.log
  shift 2
  rm -f "$log"
  timeout 15 qemu-system-aarch64 -M virt -cpu "$cpu" "$@" -nographic \
    -kernel target/aarch64-unknown-none/release/haiku-arm64 > "$log" 2>&1 </dev/null
  echo "--- $name ---"
  grep -F "[cpu]" "$log"
}

check() { # $1 = nome, $2 = riga attesa (regex estesa)
  if grep -qE "$2" "build-cpu-$1.log"; then echo "OK    $2"; else echo "FALLITO $2"; fail=1; fi
}

common() {
  check "$1" "\[cpu\] ok: [0-9]+ lavori pesanti su [0-9]+ pacchett[oi], calcolati sui core scelti"
  check "$1" "\[cpu\] ok: monolite informato, [0-9]+ thread in uso"
  check "$1" "\[cpu\] ok: lavori chiusi, risorse libere"
  check "$1" "\[cpu\] scheduler delle app: [0-9]+ core per le app, scelti dalla federazione"
  check "$1" "\[cpu\] app 1: core( [0-9]+)+, processori [0-9]+"
  check "$1" "\[ok\] app a piu' thread in "
  check "$1" "\[ok\] scheduler: "
  check "$1" "\[cpu\] ok: organizzatore, 4 thread in corso"
  if grep -qF "[cpu] ERRORE" "build-cpu-$1.log"; then echo "FALLITO $1: [cpu] ERRORE"; fail=1; fi
}

# 1. Due socket con due thread per core e due nodi NUMA (server).
boot a72x2 cortex-a72 -smp 8,sockets=2,cores=2,threads=2 -m 256M \
  -object memory-backend-ram,id=m0,size=128M -object memory-backend-ram,id=m1,size=128M \
  -numa node,nodeid=0,cpus=0-3,memdev=m0 -numa node,nodeid=1,cpus=4-7,memdev=m1
check a72x2 "\[cpu\] Arm CORTEX-A72 parte 0xd08"
check a72x2 "\[cpu\] device tree: 8 CPU, 8 con posizione da cpu-map"
check a72x2 "\[cpu\] 2 pacchetti, 8 CPU logiche, 4 core fisici, nodi NUMA 2, istruzioni uguali"
check a72x2 "\[cpu\] pacchetto 1: 4 logiche, 2 core, nodo 1"
check a72x2 "\[cpu\] ok: 2 lavori pesanti su 2 pacchetti"
check a72x2 "\[cpu\] ok: pacchetto [01] guasto, 1 lavori ripartiti sugli altri"
check a72x2 "organizzatore, .*processore [0-3] guasto, liberato in [0-9]+ ms e thread ripresi sugli altri; ripartito, carico diviso di nuovo"
common a72x2

# 2. Quattro socket Neoverse N2 (Armv9, come i server Arm a più processori).
boot n2x4 neoverse-n2 -smp 8,sockets=4,cores=2 -m 256M
check n2x4 "\[cpu\] Arm NEOVERSE-N2 parte 0xd49"
check n2x4 "\[cpu\] istruzioni: armv9\.0"
check n2x4 "\[cpu\] 4 pacchetti, 8 CPU logiche, 8 core fisici"
check n2x4 "\[cpu\] ok: 4 lavori pesanti su [34] pacchetti"
check n2x4 "organizzatore, .*processore [0-3] guasto, liberato in [0-9]+ ms e thread ripresi sugli altri; ripartito, carico diviso di nuovo"
common n2x4

# 3. Fujitsu A64FX, due socket.
boot a64fx a64fx -smp 4,sockets=2,cores=2 -m 256M
check a64fx "\[cpu\] Fujitsu A64FX"
check a64fx "\[cpu\] 2 pacchetti, 4 CPU logiche, 4 core fisici"
check a64fx "organizzatore, .*processore [0-3] guasto, liberato in [0-9]+ ms e thread ripresi sugli altri; ripartito, carico diviso di nuovo"
common a64fx

# 4. Solo core piccoli (Cortex-A55, telefono economico): tutti uguali, niente classe E.
boot a55 cortex-a55 -smp 4 -m 256M
check a55 "\[cpu\] Arm CORTEX-A55 parte 0xd05"
check a55 "\[cpu\] 1 pacchetto, 4 CPU logiche, 4 core fisici, nodi NUMA 1"
if grep -qF " E)" build-cpu-a55.log; then echo "FALLITO a55: core piccoli segnati come E"; fail=1; fi
check a55 "organizzatore, 4 thread in corso \([0-9]+ spostamenti, [1-9][0-9]* turni\)" # 4 thread, 3 core
common a55
exit $fail
