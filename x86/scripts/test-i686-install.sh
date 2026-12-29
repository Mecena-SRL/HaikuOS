#!/usr/bin/env bash
# Installazione su un PC a 32 bit in QEMU (BIOS), senza compilare il kernel x86-64: chiavetta live con un archivio
# "inst" come quello di mkiso.sh (al posto del kernel a 64 bit un segnaposto col suo pacco in coda, niente firme),
# procedura guidata da tastiera su un disco vuoto, poi avvio dal solo disco. Dopo test-i686.sh (usa loader.elf
# e kernel32.bin). Requisiti: qemu-system-i386, grub-pc-bin, xorriso, lz4.
set -euo pipefail
cd "$(dirname "$0")/.."
T=build/inst32 && rm -rf $T && mkdir -p $T/esp/BIOS $T/esp/EFI/BOOT $T/esp/boot/grub $T/iso/boot/grub
head -c 1M /dev/urandom > $T/nudo && lz4 -l -q -f $T/nudo $T/esp/boot/kernel.bin
python3 -c 'import struct,sys; p=b"HPAK"+bytes(4092); sys.stdout.buffer.write(p+struct.pack("<I",len(p))+b"PAKT")' > $T/coda
cp build/loader.elf build/kernel32.bin $T/esp/boot/
touch $T/esp/EFI/BOOT/BOOTX64.EFI
sed 's/^set timeout=.*/set timeout=1/; /nvfw/,/fi/d' scripts/grub.cfg > $T/esp/boot/grub/grub.cfg
printf '%s\n' 'search --no-floppy --label HAIKUOS --set=root' 'set prefix=($root)/boot/grub' 'configfile $prefix/grub.cfg' > $T/early.cfg
grub-mkimage -O i386-pc -d /usr/lib/grub/i386-pc -c $T/early.cfg -p /boot/grub -o $T/core.img \
  biosdisk part_gpt fat normal configfile search search_label test loadenv regexp echo multiboot2 all_video gfxterm serial reboot halt
python3 scripts/biosboot.py /usr/lib/grub/i386-pc/boot.img $T/core.img $T/esp/BIOS >/dev/null
cp $T/esp/boot/grub/grub.cfg $T/iso/boot/grub/
cp build/loader.elf build/kernel32.bin $T/iso/boot/
cat $T/esp/boot/kernel.bin $T/coda > $T/iso/boot/kernel.bin
tar --format=ustar -cf - -C $T/esp BIOS EFI boot | gzip -9n > $T/iso/boot/inst.tgz
# Come mkiso.sh: solo i moduli elencati. Con `gzio` GRUB aprirebbe da sé l'archivio, che invece arriva compresso.
grub-mkrescue -d /usr/lib/grub/i386-pc --install-modules="" --fonts="" --locales="" --themes="" \
  --modules="normal part_msdos part_gpt iso9660 search multiboot2 all_video gfxterm serial test echo font reboot halt" \
  -o $T/live.iso $T/iso 2>/dev/null
truncate -s 3G $T/disco.img
# AHCI=1: il disco sta su un controller SATA invece che IDE.
DISCO="-drive file=$T/disco.img,format=raw,if=ide"
[ -z "${AHCI:-}" ] || DISCO="-drive id=d0,file=$T/disco.img,format=raw,if=none -device ahci,id=sata -device ide-hd,drive=d0,bus=sata.0"

qemu() { # $1 log, poi le opzioni
  local log=$1; shift
  rm -f $T/qmp.sock "$log"
  qemu-system-i386 -cpu coreduo -m ${RAM:-1G} -vga std -display none -no-reboot -serial file:"$log" \
    $DISCO -qmp unix:$T/qmp.sock,server,nowait "$@" >/dev/null 2>&1 &
  PID=$!
}
aspetta() { for _ in $(seq 600); do grep -Eqs "$2" "$1" && return 0; kill -0 $PID 2>/dev/null || break; sleep 0.5; done; return 1; }
tasti() { python3 - $T/qmp.sock "$@" <<'PY'
import json, socket, sys, time
s = socket.socket(socket.AF_UNIX); s.connect(sys.argv[1]); f = s.makefile("rw"); f.readline()
def cmd(e, **a):
    f.write(json.dumps({"execute": e, "arguments": a}) + "\n"); f.flush()
    while "return" not in (r := f.readline()) and "error" not in r: pass
cmd("qmp_capabilities")
for k in sys.argv[2:]:
    if k.startswith("shot:"): cmd("screendump", filename=k[5:])
    else: cmd("send-key", keys=[{"type": "qcode", "data": k}])
    time.sleep(1)
PY
}
qemu $T/live.log -cdrom $T/live.iso -boot d
aspetta $T/live.log "installazione: pronta" || { echo "FALLITO: l'installer non si apre"; cat $T/live.log; kill $PID; exit 1; }
# Benvenuto, disco (il primo), schema consigliato, «Tu» (nome, password due volte), conferma.
tasti shot:$T/benvenuto.ppm ret down shot:$T/disco.ppm ret ret p r o v a tab u v a s tab u v a s shot:$T/tu.ppm ret shot:$T/conferma.ppm
[ -n "${SOLO_SCHERMI:-}" ] || tasti ret
aspetta $T/live.log "installazione: fatto|errore|PANIC" || true
tasti shot:$T/fine.ppm; kill $PID; wait $PID 2>/dev/null || true
cat $T/live.log
grep -q "installazione: fatto" $T/live.log || { echo "FALLITO: installazione"; exit 1; }

# Dal solo disco: chiede la password scelta; una sbagliata non passa, quella giusta apre la casa cifrata.
qemu $T/disco.log
aspetta $T/disco.log "primo fotogramma|PANIC" || true
tasti shot:$T/blocco.ppm n o ret
grep -q "casa aperta" $T/disco.log && { echo "FALLITO: password sbagliata accettata"; exit 1; }
tasti u v a s ret
aspetta $T/disco.log "casa aperta|PANIC" || true
tasti shot:$T/aperta.ppm
kill $PID; wait $PID 2>/dev/null || true
cat $T/disco.log
for m in "disco: file system montato" "accesso richiesto" "casa aperta" "primo fotogramma"; do
  grep -q "$m" $T/disco.log || { echo "FALLITO avvio dal disco: manca «$m»"; exit 1; }
done
! grep -q "chiavetta live" $T/disco.log && echo "OK      installato, avviato dal disco, accesso con password" || { echo "FALLITO avvio dal disco"; exit 1; }
