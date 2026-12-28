#!/usr/bin/env bash
# Storage a componenti atomici (docs/storage-atoms.md) in QEMU: IDE, AHCI (NCQ) e NVMe insieme.
# Ogni disco con area di prova (marcatore nell'ultimo settore, scripts/blk-area.py) viene
# scritto, riletto e verificato; la velocità si stampa. Poi 1 MB dell'area si scarta (TRIM).
# Un disco senza marcatore non deve cambiare di un byte. Due avvii: il primo calibra le manopole, il secondo le carica.
# Richiede build/haikuos.img (scripts/build.sh).
set -uo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"
B=build
# IDE master: l'immagine di avvio allungata a 136 MB, area dopo i primi 110 MB (codice e dati).
cp $B/haikuos.img $B/st-ide.img && truncate -s 136M $B/st-ide.img
dd if=/dev/zero of=$B/st-ide.img bs=512 seek=222576 count=2 conv=notrunc status=none # profilo nuovo
python3 scripts/blk-area.py $B/st-ide.img 229376
# AHCI porta 0 e NVMe: dischi di prova da 64 MB con dati casuali fuori dall'area.
for d in ahci nvme; do
  head -c 64M /dev/urandom > $B/st-$d.img
  python3 scripts/blk-area.py $B/st-$d.img 2048
done
# AHCI porta 1: disco "dell'utente" senza marcatore. Non va mai scritto.
head -c 16M /dev/urandom > $B/st-user.img

sums() { # impronta delle parti che le prove non devono toccare
  # IDE: codice e file fino a LBA 222512; 222512.. e 222576.. sono salvataggi e profilo (storage.rs).
  head -c $((222512*512)) $B/st-ide.img | sha256sum
  for d in ahci nvme; do head -c $((2048*512)) $B/st-$d.img | sha256sum; tail -c 512 $B/st-$d.img | sha256sum; done
  tail -c 512 $B/st-ide.img | sha256sum
  sha256sum < $B/st-user.img
}
before="$(sums)"

boot() { # $1 = file di log
  rm -f "$1"
  qemu-system-x86_64 \
    -drive file=$B/st-ide.img,format=raw,if=ide,index=0,media=disk \
    -device ahci,id=ahci0 \
    -drive file=$B/st-ahci.img,format=raw,if=none,id=sata0,discard=unmap -device ide-hd,drive=sata0,bus=ahci0.0 \
    -drive file=$B/st-user.img,format=raw,if=none,id=sata1 -device ide-hd,drive=sata1,bus=ahci0.1 \
    -drive file=$B/st-nvme.img,format=raw,if=none,id=nv0,discard=unmap -device nvme,serial=haiku-nvme0,drive=nv0 \
    -m 256M -display none -device VGA,vgamem_mb=64 -no-reboot -serial file:"$1" >/dev/null 2>&1 &
  local pid=$!
  for _ in $(seq 1 120); do
    sleep 0.5
    grep -qF "[blk] prova:" "$1" 2>/dev/null && break
    grep -qF "[PANIC]" "$1" 2>/dev/null && break
  done
  sleep 0.5
  kill $pid 2>/dev/null; wait $pid 2>/dev/null
  grep -E "^\[(blk|ahci|errore|PANIC)\]|\[ok\] NVMe|\[profilo\] (calibrazione (nvme|ahci)|caricato|nvme|ahci)" "$1"
}

fail=0
check() { if grep -qF "$2" "$1"; then echo "OK    $2"; else echo "FALLITO $2"; fail=1; fi; }
absent() { if grep -qF "$2" "$1"; then echo "FALLITO presente: $2"; fail=1; else echo "OK    assente: $2"; fi; }

echo "--- avvio 1: calibra ---"
boot $B/storage1.log
for d in ide0 ahci0 nvme0; do check $B/storage1.log "[blk] $d: area di prova"; done
check $B/storage1.log "[blk] ahci1: settore 0 letto; nessuna area di prova: nessuna scrittura"
check $B/storage1.log "[ahci] NCQ attivo"
check $B/storage1.log "[ok] NVMe: 1 dischi"
check $B/storage1.log "[profilo] calibrazione nvme.blocco"
check $B/storage1.log "[profilo] calibrazione nvme.coda"
check $B/storage1.log "[profilo] calibrazione ahci.blocco"
check $B/storage1.log "[profilo] calibrazione ahci.coda"
check $B/storage1.log "[blk] nvme0: salute ok"
check $B/storage1.log "[blk] ahci0: salute ok"
check $B/storage1.log "[blk] ide0: salute: nessun dato"
check $B/storage1.log "[blk] ahci0: TRIM di 1024 KB riuscito"
check $B/storage1.log "[blk] nvme0: TRIM di 1024 KB riuscito"
check $B/storage1.log "rilettura a zeri ok"
check $B/storage1.log "[blk] prova: 4 dischi su 4 ok"
absent $B/storage1.log "[errore]"
absent $B/storage1.log "[PANIC]"
echo "--- avvio 2: profilo caricato ---"
boot $B/storage2.log
check $B/storage2.log "[profilo] caricato: 6 manopole, calibrazione saltata"
check $B/storage2.log "[blk] prova: 4 dischi su 4 ok"
absent $B/storage2.log "[profilo] calibrazione"
absent $B/storage2.log "[errore]"
echo "--- TRIM visto dall'ospite (discard=unmap) ---"
for d in ahci nvme; do # primo MB dell'area a zeri, il settore dopo con i dati dello schema
  if python3 -c "
import sys; f = open('$B/st-$d.img', 'rb'); f.seek(2048 * 512)
a, b = f.read(1 << 20), f.read(512)
sys.exit(0 if a == bytes(len(a)) and b != bytes(512) else 1)"; then echo "OK    $d: 1 MB scartato, il resto intatto"; else echo "FALLITO $d: TRIM non arrivato al file"; fail=1; fi
done
echo "--- dati fuori dall'area ---"
if [ "$before" == "$(sums)" ]; then echo "OK    nessun byte cambiato fuori dalle aree di prova"; else echo "FALLITO dati fuori dall'area cambiati"; fail=1; fi
exit $fail
