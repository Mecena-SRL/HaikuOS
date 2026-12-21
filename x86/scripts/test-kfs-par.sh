#!/usr/bin/env bash
# Misura in QEMU: Kintsugi con un core e con tutti (feature prova-kfs-par). Uso: test-kfs-par.sh [core]
set -uo pipefail
cd "$(dirname "$0")/.."
KERNEL_FEATURES=prova-kfs-par bash scripts/build.sh >/dev/null 2>&1 || { echo "ERRORE compilazione"; exit 1; }
D="$(mktemp -d)"
trap 'rm -rf "$D"' EXIT
mv build/haikuos.img "$D/os.img"
bash scripts/build.sh >/dev/null 2>&1 || { echo "ERRORE compilazione"; exit 1; } # torna l'immagine normale
truncate -s 128M "$D/k.img"
timeout 120 qemu-system-x86_64 -smp "${1:-4}" -accel tcg,thread=multi -m 256M -display none -device VGA,vgamem_mb=64 -no-reboot \
  -drive file="$D/os.img",format=raw,if=ide,index=0 -drive file="$D/k.img",format=raw,if=ide,index=1 -serial file:"$D/serial.log" &
Q=$!
for _ in $(seq 240); do
  grep -aqE "Kintsugi: parallelo|PANIC|ECCEZIONE" "$D/serial.log" 2>/dev/null && break
  sleep 0.5
done
kill "$Q" 2>/dev/null; wait "$Q" 2>/dev/null
grep -aE "Kintsugi: parallelo|PANIC|ECCEZIONE" "$D/serial.log"
grep -aqF "[ok] Kintsugi: parallelo" "$D/serial.log"
