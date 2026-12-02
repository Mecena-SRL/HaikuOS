#!/usr/bin/env bash
# Profilo macchina (docs/machine-profile.md) in QEMU: tre avvii sulla stessa immagine.
# 1) disco nuovo: calibra e salva; 2) stessa macchina: carica, niente calibrazione;
# 3) RAM diversa (impronta cambiata): ricalibra. Richiede build/haikuos.img (scripts/build.sh).
set -uo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"
cp build/haikuos.img build/profile.img
# Area del profilo (kernel/src/storage.rs: PROFILE, LBA 15064): azzerata, come su un disco nuovo.
dd if=/dev/zero of=build/profile.img bs=512 seek=15064 count=2 conv=notrunc status=none

boot() { # $1 = RAM, $2 = file di log
  rm -f "$2"
  timeout 8 qemu-system-x86_64 -drive file=build/profile.img,format=raw,if=ide,index=0,media=disk \
    -m "$1" -display none -device VGA,vgamem_mb=64 -no-reboot -serial file:"$2" >/dev/null 2>&1
  grep -F "[profilo]" "$2"
}

fail=0
check() { # $1 = log, $2 = riga attesa
  if grep -qF "$2" "$1"; then echo "OK    $2"; else echo "FALLITO $2"; fail=1; fi
}

echo "--- avvio 1: disco nuovo ---"
boot 128M build/profile1.log
check build/profile1.log "[profilo] nessun profilo: calibro"
check build/profile1.log "[profilo] calibrazione blit"
check build/profile1.log "[profilo] calibrazione fill"
check build/profile1.log "[profilo] salvato su disco"
echo "--- avvio 2: stessa macchina ---"
boot 128M build/profile2.log
check build/profile2.log "[profilo] caricato: 2 manopole, calibrazione saltata"
if grep -qF "[profilo] calibrazione" build/profile2.log; then echo "FALLITO calibrazione ripetuta"; fail=1; fi
echo "--- avvio 3: RAM diversa ---"
boot 256M build/profile3.log
check build/profile3.log "[profilo] hardware cambiato: ricalibro"
check build/profile3.log "[profilo] salvato su disco"
exit $fail
