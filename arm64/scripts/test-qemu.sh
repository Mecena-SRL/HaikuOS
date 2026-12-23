#!/usr/bin/env bash
# Build ARM64 e avvio headless su QEMU virt: seriale in uscita e un carattere in ingresso (interrupt UART).
set -uo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"
cargo build --release || exit 1
fail=0
for gic in 2 3; do
LOG=build-serial-gic$gic.log
rm -f "$LOG"
(sleep 2; printf 'K') | timeout 6 qemu-system-aarch64 -M virt,gic-version=$gic -cpu cortex-a72 -smp 4 -m 128M -nographic \
  -kernel target/aarch64-unknown-none/release/haiku-arm64 > "$LOG" 2>&1
echo "--- seriale, GICv$gic ---"; cat "$LOG"
# La risposta all'interrupt può cadere a metà di un'altra riga: si guarda anche il registro senza.
for pat in "HaikuOS 0.1 - kernel ARM64" "EL1" "vettori di eccezione: BRK gestito" "timer generico: [0-9]* Hz" "MMU attiva" "profilo\\] core Arm Cortex-A72 r0p3, isa: .*asimd" "GIC e UART RX" "RX:K" "timer con interrupt: 3 tick" "canale mk: code condivise, guasti, watchdog" "RAM dal device tree: 128 MB" "schermo, suono e tocco dietro il canale mk" "core attivi: 4" "heap: allocazioni da tutti i core insieme" "scheduler: 3 core pesanti" "monolite: quote, riserva 10%, revoca" "sandbox app: minimo, crescita, riserva, revoca" "app in EL0: quote dal monolite, kernel non raggiungibile, guasti isolati" "app a piu' thread in EL0: " "prelazione in EL0: 2 app infinite a turni sul core 0, 20 turni dal timer" "app da file ELF in EL0" "app sicure in EL0: registri a zero"; do
  if grep -qE "$pat" "$LOG" <(perl -0pe 's/RX:K\r*\n//' "$LOG"); then echo "OK    $pat"; else echo "FALLITO $pat"; fail=1; fi
done
done
exit $fail
