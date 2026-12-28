#!/usr/bin/env bash
# Scrittura sulle chiavette USB sotto carico (docs/atomic-protocols.md, §8), in QEMU: 24 MB su VELOCE
# (exfat, fat32, ext4, ntfs o hfs), riletti dal kernel e giudicati da fsck; PROTETTA (interruttore di sola
# lettura) deve dirlo e non cambiare di un byte. Il giro di File e lo stacco sono in test-usb-file.sh.
# Compila con la feature `usb-test`; con SENZA_BUILD=1 usa l'immagine che c'è.
set -uo pipefail
cd "$(dirname "$0")/.."
TIPO=${1:-exfat}
[ -n "${SENZA_BUILD:-}" ] || KERNEL_FEATURES=usb-test bash scripts/build.sh >/dev/null 2>&1 || { echo "FALLITO build"; exit 1; }
F=build/usb-scrivi.log
rm -f $F build/qmp-scrivi.sock
fa() { # file, tipo, etichetta
  rm -f "$1"; truncate -s 96M "$1"
  case "$2" in
    exfat) mkfs.exfat -L "$3" "$1" ;;
    fat32) mkfs.vfat -F 32 -n "$3" "$1" ;;
    ext4) mke2fs -qF -t ext4 -L "$3" "$1" ;;
    ntfs) mkntfs -Fq -L "$3" "$1" ;;
    hfs) mkfs.hfsplus -v "$3" "$1" ;;
  esac >/dev/null 2>&1
}
fa build/usb-s.img "$TIPO" VELOCE && fa build/usb-w.img fat32 PROTETTA || { echo "FALLITO mkfs"; exit 1; }
PRIMA=$(sha256sum <build/usb-w.img)
timeout 200 qemu-system-x86_64 -smp 4 -m 512M -display none -device VGA,vgamem_mb=64 -no-reboot -nic none \
  -drive file=build/haikuos.img,format=raw,if=ide,index=0,media=disk,snapshot=on -device qemu-xhci,id=xhci,p2=8,p3=8 \
  -blockdev driver=raw,node-name=s,file.driver=file,file.filename=build/usb-s.img -device usb-storage,bus=xhci.0,drive=s \
  -blockdev driver=raw,node-name=w,read-only=on,file.driver=file,file.filename=build/usb-w.img -device usb-storage,bus=xhci.0,drive=w \
  -serial file:$F -qmp unix:build/qmp-scrivi.sock,server,nowait &
QEMU_PID=$!
aspetta() { for _ in $(seq 1 300); do grep -qF -e "$1" -e "[PANIC]" -e "[ECCEZIONE]" $F 2>/dev/null && return; sleep 0.5; done; }
aspetta "[desk] scrivania pronta"
python3 - build/qmp-scrivi.sock <<'EOF'
import socket, sys, time
s = socket.socket(socket.AF_UNIX); s.connect(sys.argv[1]); time.sleep(1)
s.sendall(b'{"execute":"qmp_capabilities"}{"execute":"send-key","arguments":{"keys":[{"type":"qcode","data":"ret"}]}}'); time.sleep(1)
EOF
aspetta "[usb] velocita' 3"; aspetta "[usb] protetta"
kill "$QEMU_PID" 2>/dev/null
wait "$QEMU_PID" 2>/dev/null
grep -aE "^\[usb\] (volume|chiavetta|velocita|protetta|errore)|PANIC|ECCEZIONE" $F
echo "--- verifica ($TIPO) ---"
fail=0
ok() { if eval "$2"; then echo "OK    $1"; else echo "FALLITO $1"; fail=1; fi; }
ok "tre file da 8 MB scritti e riletti uguali" '[ "$(grep -acE "velocita. [123]: uguale" $F)" = 3 ]'
ok "protetta: lo dice" 'grep -aqF "[usb] protetta: La chiavetta è protetta dalla scrittura" $F'
ok "protetta: nessun byte cambiato" '[ "$PRIMA" = "$(sha256sum <build/usb-w.img)" ]'
ok "niente panico" '! grep -aqE "PANIC|ECCEZIONE" $F'
# Spenta senza espellerla: ogni scrittura era già tutta sul supporto.
case "$TIPO" in
  exfat) fsck.exfat -n build/usb-s.img ;;
  fat32) fsck.vfat -n build/usb-s.img ;;
  ext4) e2fsck -fn build/usb-s.img ;;
  ntfs) ntfsfix -n build/usb-s.img ;;
  hfs) fsck.hfsplus -fn build/usb-s.img ;;
esac >build/fsck.txt 2>&1
R=$?; cat build/fsck.txt
ok "fsck: volume pulito" "[ $R = 0 ]"
exit $fail
