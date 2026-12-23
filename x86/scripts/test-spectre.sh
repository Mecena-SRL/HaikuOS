#!/usr/bin/env bash
# Difese da Spectre (x86/kernel/src/spectre.rs): nessun salto indiretto nudo nel kernel, e avvio con una CPU
# finta che ha tutte le difese (`prova-spectre`: QEMU senza KVM non ha quei registri, ma accetta le scritture).
# QEMU non riproduce la falla: qui si prova che le difese ci sono e che il sistema funziona.
# Ricompila il kernel, poi rimette l'immagine com'era.
set -uo pipefail
cd "$(dirname "$0")/.."
elf=kernel/target/x86_64-haikuos/release/haiku-kernel
fail=0
[ -f "$elf" ] && [ -f build/haikuos.img ] || bash scripts/build.sh >/dev/null 2>&1 || { echo "FALLITO build"; exit 1; }
nudi() { # salti e chiamate indirette nel binario $1
  local d; d=$(objdump -d --no-show-raw-insn "$1") || return 1
  [ "$(grep -cE 'call .*<__x86_indirect_thunk_r11>|jmp .*<__x86_indirect_thunk_r11>' <<<"$d")" -gt 100 ] || { echo "retpoline mai usati"; return 1; }
  grep -E '\s(call|jmp|notrack jmp)\s+\*' <<<"$d" | head -5 || true   # nessuno trovato: va bene, non è un errore
}
n=$(nudi "$elf") && [ -z "$n" ] && echo "OK    nessun salto indiretto senza retpoline" || { echo "FALLITO salti indiretti nudi:"; echo "$n"; fail=1; }

cp build/haikuos.img build/spectre-prima.img
KERNEL_FEATURES=prova-spectre bash scripts/build.sh >build/spectre-build.log 2>&1 || { echo "FALLITO build"; tail -5 build/spectre-build.log; exit 1; }
mv build/haikuos.img build/spectre.img
mv build/spectre-prima.img build/haikuos.img
rm -f build/spectre.log
timeout 100 qemu-system-x86_64 -smp 4 -m 512M -cpu qemu64,vendor=GenuineIntel -display none -device VGA,vgamem_mb=64 -no-reboot \
  -drive file=build/spectre.img,format=raw,if=ide,index=0 -serial file:build/spectre.log >/dev/null 2>&1 &
pid=$!
while kill -0 $pid 2>/dev/null; do
  grep -qaF -e "[desk] scrivania pronta" -e "[PANIC]" -e "[ECCEZIONE]" build/spectre.log 2>/dev/null && break
  sleep 0.5
done
kill $pid 2>/dev/null; wait $pid 2>/dev/null
for r in "[ok] Spectre: salti del kernel protetti dalla CPU" "[ok] Spectre: barriera tra un programma e l'altro" \
  "[ok] Spectre: barriera a ogni cambio di programma" "[ok] programma Linux in ring 3, e uno Windows" "[desk] scrivania pronta"; do
  if grep -qaF "$r" build/spectre.log; then echo "OK    $r"; else echo "FALLITO $r"; fail=1; fi
done
if grep -aE "PANIC|ECCEZIONE" build/spectre.log; then fail=1; fi
exit $fail
