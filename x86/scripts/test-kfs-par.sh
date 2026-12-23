#!/usr/bin/env bash
# Misura in QEMU: Kintsugi con un core e con tutti, e il registro dei salvataggi (feature prova-kfs-par). Poi toglie
# la corrente subito dopo l'ultimo salvataggio: al riavvio deve esserci. Uso: test-kfs-par.sh [core]
set -uo pipefail
cd "$(dirname "$0")/.."
KERNEL_FEATURES=prova-kfs-par bash scripts/build.sh >/dev/null 2>&1 || { echo "ERRORE compilazione"; exit 1; }
D="$(mktemp -d)"
trap 'rm -rf "$D"' EXIT
mv build/haikuos.img "$D/os.img"
bash scripts/build.sh >/dev/null 2>&1 || { echo "ERRORE compilazione"; exit 1; } # torna l'immagine normale
fail=0
# Accende la macchina e toglie la corrente appena il registro seriale dice $1.
avvio() {
  : > "$D/serial.log"
  timeout 120 qemu-system-x86_64 -smp "$2" -accel tcg,thread=multi -m "$m" -display none -device VGA,vgamem_mb=64 -no-reboot \
    -drive file="$D/os.img",format=raw,if=ide,index=0,snapshot=on -drive file="$D/k.img",format=raw,if=ide,index=1 -serial file:"$D/serial.log" &
  local q=$!
  for _ in $(seq 480); do
    grep -aqE "$1" "$D/serial.log" 2>/dev/null && break
    sleep 0.25
  done
  kill -9 "$q" 2>/dev/null; wait "$q" 2>/dev/null
}
# Con 256 MB il kernel ha solo l'heap da 2 MB: pochi lavori insieme, ma non deve finire la memoria.
for m in 256M 512M; do
  rm -f "${D:?}/k.img" "${D:?}/serial.log"
  truncate -s 128M "$D/k.img"
  avvio 'registro: [2l]|PANIC|ECCEZIONE|ERRORE' "${1:-4}"
  echo "$m: $(grep -aE "Kintsugi: (parallelo|registro)|PANIC|ECCEZIONE" "$D/serial.log")"
  grep -aqF "[ok] Kintsugi: parallelo" "$D/serial.log" && grep -aqF "[ok] Kintsugi: registro: 20" "$D/serial.log" || fail=1
  avvio 'registro: |PANIC|ECCEZIONE' "${1:-4}"
  echo "$m, riacceso: $(grep -aE "Kintsugi: (ripresi|registro)|PANIC|ECCEZIONE" "$D/serial.log")"
  grep -aqF "[ok] Kintsugi: ripresi" "$D/serial.log" && grep -aqF "[ok] Kintsugi: registro: l'ultimo" "$D/serial.log" || fail=1
done
exit $fail
