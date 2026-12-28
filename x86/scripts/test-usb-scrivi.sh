#!/usr/bin/env bash
# Scrittura sulle chiavette USB (docs/atomic-protocols.md, §8), in QEMU. Tre chiavette:
# SCRIVI (`bash scripts/test-usb-scrivi.sh exfat|fat32|ext4|hfs`): il kernel fa il giro di File (crea,
# riscrive, rinomina, sposta, butta, espelle), poi la si stacca, la si ricollega e la si rilegge; alla
# fine la giudicano fsck e un lettore non nostro. PROTETTA: non cambia un byte.
# STRAPPO: si stacca mentre scrive, e resta leggibile.
# Compila con la feature `usb-test`; con SENZA_BUILD=1 usa l'immagine che c'è.
set -uo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"
TIPO=${1:-exfat}
[ -n "${SENZA_BUILD:-}" ] || KERNEL_FEATURES=usb-test bash scripts/build.sh >/dev/null 2>&1 || { echo "FALLITO build"; exit 1; }
F=build/usb-scrivi.log
rm -f $F build/qmp-scrivi.sock
fa() { # file, tipo, etichetta
  rm -f "$1"; truncate -s 96M "$1"
  case "$2" in
    exfat) mkfs.exfat -L "$3" "$1" ;;
    fat32) mkfs.vfat -F 32 -s 1 -n "$3" "$1" ;;
    ext4) mke2fs -qF -t ext4 -L "$3" "$1" ;;
    hfs) mkfs.hfsplus -v "$3" "$1" ;;
  esac >/dev/null
}
fa build/usb-s.img "$TIPO" SCRIVI && fa build/usb-p.img "$TIPO" PROTETTA && fa build/usb-x.img "$TIPO" STRAPPO || { echo "FALLITO mkfs"; exit 1; }
PRIMA=$(sha256sum <build/usb-p.img)
timeout 300 qemu-system-x86_64 -smp 4 -m 512M -display none -device VGA,vgamem_mb=64 -no-reboot -nic none \
  -drive file=build/haikuos.img,format=raw,if=ide,index=0,media=disk,snapshot=on -device qemu-xhci,id=xhci,p2=8,p3=8 \
  -blockdev driver=raw,node-name=s,file.driver=file,file.filename=build/usb-s.img -device usb-storage,bus=xhci.0,drive=s,id=us \
  -blockdev driver=raw,node-name=p,read-only=on,file.driver=file,file.filename=build/usb-p.img -device usb-storage,bus=xhci.0,drive=p,id=up \
  -blockdev driver=raw,node-name=x,file.driver=file,file.filename=build/usb-x.img \
  -serial file:$F -qmp unix:build/qmp-scrivi.sock,server,nowait &
QEMU_PID=$!
for _ in $(seq 1 300); do
  grep -qF -e "[desk] scrivania pronta" -e "[PANIC]" -e "[ECCEZIONE]" $F 2>/dev/null && break
  sleep 0.5
done
python3 - build/qmp-scrivi.sock $F <<'EOF'
import json, socket, sys, time
s = socket.socket(socket.AF_UNIX); s.connect(sys.argv[1])
f = s.makefile("rw"); f.readline()
def cmd(c, **a):
    f.write(json.dumps({"execute": c, "arguments": a}) + "\n"); f.flush()
    while True:
        r = json.loads(f.readline())
        if "return" in r or "error" in r:
            return r
def wait(t, n=1, sec=60):
    end = time.time() + sec
    while open(sys.argv[2], errors="replace").read().count(t) < n and time.time() < end:
        time.sleep(0.1)
cmd("qmp_capabilities")
time.sleep(1); cmd("send-key", keys=[{"type": "qcode", "data": "ret"}])  # accesso
wait("[usb] espulsa la chiavetta SCRIVI"); wait("[usb] prova su protetta")
# Espulsa ma ancora attaccata: non deve ricomparire da sola.
time.sleep(3)
cmd("device_del", id="us"); time.sleep(2)
cmd("device_add", driver="usb-storage", bus="xhci.0", drive="s", id="us2")
wait("[usb] chiavetta SCRIVI:", 2)
cmd("device_add", driver="usb-storage", bus="xhci.0", drive="x", id="ux")
wait("[usb] strappo: scrivo"); time.sleep(0.4)
cmd("device_del", id="ux")
wait("[usb] staccata la chiavetta STRAPPO"); time.sleep(1)
cmd("device_add", driver="usb-storage", bus="xhci.0", drive="x", id="ux2")
wait("[usb] chiavetta STRAPPO:", 2); time.sleep(1)
EOF
kill "$QEMU_PID" 2>/dev/null
wait "$QEMU_PID" 2>/dev/null
grep -aE "^\[usb\] (volume|chiavetta|staccat|espuls|prova|strappo|velocita|letto|non letto)|PANIC|ECCEZIONE" $F
echo "--- verifica ($TIPO) ---"
fail=0
ok() { if eval "$2"; then echo "OK    $1"; else echo "FALLITO $1"; fail=1; fi; }
volte() { [ "$(grep -acF -- "$1" $F)" -eq "$2" ]; }
ok "giro di scrittura riuscito" 'volte "[usb] prova di scrittura: Ok(())" 1'
ok "espulsa resta espulsa finché non si ricollega" 'volte "[usb] chiavetta SCRIVI:" 2'
ok "ricollegata: 4 file (e i due nella cartella restano)" 'volte "[usb] chiavetta SCRIVI: 4 file e 2 cartelle" 1'
ok "protetta riconosciuta" 'grep -aE "volume PROTETTA .*in sola lettura" $F >/dev/null'
ok "protetta: rifiuta" 'volte "[usb] prova su protetta: Err(\"Il volume è in sola lettura\")" 1'
ok "protetta: nessun byte cambiato" '[ "$PRIMA" = "$(sha256sum <build/usb-p.img)" ]'
ok "strappo: errore, non panico" 'volte "[usb] strappo: fermato alla scrittura" 1 && ! grep -aqE "PANIC|ECCEZIONE" $F'
# Il file riscritto è quello di prima o quello nuovo, intero: 8 MB, riletto dopo lo strappo.
ok "strappo: il file si rilegge" '[ "$(grep -acE "letto strappo.bin byte 8388608" $F)" -ge 1 ]'
case "$TIPO" in
  exfat) fsck.exfat -n build/usb-s.img ;;
  fat32) fsck.vfat -n build/usb-s.img ;;
  ext4) e2fsck -fn build/usb-s.img ;;
  hfs) fsck.hfsplus -fn build/usb-s.img ;;
esac >build/fsck.txt 2>&1
R=$?; cat build/fsck.txt
ok "fsck: volume pulito" "[ $R = 0 ]"
if [ "$TIPO" = ext4 ]; then
  ok "debugfs rilegge i testi" '[ "$(debugfs -R "cat \"/Prova/Testo rinominato.txt\"" build/usb-s.img 2>/dev/null)" = seconda ] && [ "$(debugfs -R "cat /ripreso.txt" build/usb-s.img 2>/dev/null)" = via ]'
fi
if [ "$TIPO" = fat32 ]; then
  ok "mtools rilegge i testi" '[ "$(mtype -i build/usb-s.img "::Prova/Testo rinominato.txt")" = seconda ] && [ "$(mtype -i build/usb-s.img ::ripreso.txt)" = via ]'
  mcopy -n -i build/usb-s.img "::Prova/Un file grande.bin" build/grande.bin
  ok "mtools rilegge il file grande" 'python3 -c "
import sys
b=open(\"build/grande.bin\",\"rb\").read()
sys.exit(b!=bytes(((i>>9)*7 ^ i)&255 for i in range(8<<20)))"'
  mcopy -n -i build/usb-x.img ::strappo.bin build/strappo.bin
  # Tutto di una stessa scrittura: ogni blocco da 512 byte dice da quale viene.
  ok "strappo: il file è di una scrittura sola" 'python3 -c "
import sys
b=open(\"build/strappo.bin\",\"rb\").read()
k=(b[512]-7)&255
sys.exit(len(b)!=8<<20 or b!=bytes((((i>>9)*(k+7))&255 ^ i&255) for i in range(8<<20)))"'
fi
exit $fail
