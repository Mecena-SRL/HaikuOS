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
  qemu-system-x86_64 -smp "$2" -accel tcg,thread=multi -m "$m" -display none -device VGA,vgamem_mb=64 -no-reboot \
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
# La memoria veloce su SSD: dai due dischi segnati come rotanti si legge due volte, poi dall'SSD. Al secondo avvio c'è già.
(cd ../apps/disks && cargo run -q --release --locked --example specchio -- "$D" 2 veloce) || { echo "ERRORE immagini"; exit 1; }
for giro in 1 2; do
  : > "$D/serial.log"
  qemu-system-x86_64 -smp "${1:-4}" -accel tcg,thread=multi -m 512M -display none -device VGA,vgamem_mb=64 -no-reboot \
    -drive file="$D/os.img",format=raw,if=ide,index=0,snapshot=on -device ahci,id=h \
    -drive file="$D/spec-a.img",format=raw,if=none,id=a -device ide-hd,drive=a,bus=h.0 \
    -drive file="$D/spec-b.img",format=raw,if=none,id=b -device ide-hd,drive=b,bus=h.1 \
    -drive file="$D/spec-nuovo.img",format=raw,if=none,id=v -device ide-hd,drive=v,bus=h.2,rotation_rate=1 -serial file:"$D/serial.log" &
  q=$!
  for _ in $(seq 240); do grep -aqE "scrivania pronta|PANIC|ECCEZIONE" "$D/serial.log" && break; sleep 0.25; done
  kill -9 $q 2>/dev/null; wait $q 2>/dev/null
  echo "memoria veloce, avvio $giro: $(grep -aE "Kintsugi: (memoria veloce|pool di)|PANIC|ECCEZIONE" "$D/serial.log")"
  grep -aqF "[ok] Kintsugi: memoria veloce: 6" "$D/serial.log" || fail=1
done
exit $fail
