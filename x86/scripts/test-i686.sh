#!/usr/bin/env bash
# Prova del kernel i686 in QEMU (BIOS, GRUB i386-pc), senza compilare il kernel x86-64:
#  1. CPU a 32 bit con PAE+NX+SSE2 (coreduo, senza long mode): parte il kernel i686, con un disco vuoto che al
#     primo avvio si formatta e al secondo si rimonta; la scheda audio HDA si accende; la rete prende l'indirizzo (e1000, poi la RTL8139 per i driver comuni); lo stesso con un disco SATA (AHCI);
#  2. CPU senza NX (pentium3): il loader rifiuta con "CPU NON SUPPORTATA".
# Salva lo schermo in build/i686_screen.ppm. Requisiti: qemu-system-i386, grub-pc-bin, xorriso.
set -uo pipefail
cd "$(dirname "$0")/.."
bash scripts/build32.sh || exit 1
nasm -f elf32 boot/loader.asm -o build/loader.o && ld -m elf_i386 -Ttext 0x4400000 -e _start -o build/loader.elf build/loader.o || exit 1
rm -rf build/iso32 && mkdir -p build/iso32/boot/grub
cp build/loader.elf build/kernel32.bin build/iso32/boot/
sed '/kernel.bin kernel$/d; /nvfw/,/fi/d' scripts/grub.cfg > build/iso32/boot/grub/grub.cfg
grub-mkrescue -d /usr/lib/grub/i386-pc -o build/haikuos32.iso build/iso32 2>/dev/null || exit 1
rm -rf build/iso32

rm -f build/disk32.img build/sata32.img && truncate -s 64M build/disk32.img build/sata32.img
DISCO="-drive file=build/disk32.img,format=raw,if=ide"
SATA="-drive id=s,file=build/sata32.img,format=raw,if=none -device ahci,id=a -device ide-hd,drive=s,bus=a.0"
run() { # $1 cpu, $2 log, [$3 screendump]
  rm -f "$2" build/qmp32.sock
  timeout 60 qemu-system-i386 -cpu "$1" -cdrom build/haikuos32.iso -boot d $DISCO -m 256M -vga std -display none \
    -nic user,model=${NIC:-e1000} -audiodev none,id=a -device intel-hda -device hda-output,audiodev=a -no-reboot -serial file:"$2" -qmp unix:build/qmp32.sock,server,nowait &
  local pid=$!
  # Il menu di avvio aspetta 5 secondi, poi si guarda finché il kernel ha detto la sua.
  while kill -0 "$pid" 2>/dev/null && ! grep -Eqs 'primo fotogramma|NON SUPPORTATA' "$2"; do sleep 0.5; done
  [ -n "${3:-}" ] && python3 - "$3" <<'PY'
import json, socket, sys, time
s = socket.socket(socket.AF_UNIX); s.connect("build/qmp32.sock"); f = s.makefile("rw"); f.readline()
for c in ({"execute": "qmp_capabilities"}, {"execute": "send-key", "arguments": {"keys": [{"type": "qcode", "data": "a"}]}},
          {"execute": "screendump", "arguments": {"filename": sys.argv[1]}}):
    f.write(json.dumps(c) + "\n"); f.flush(); f.readline(); time.sleep(0.5)
PY
  kill "$pid" 2>/dev/null; wait "$pid" 2>/dev/null
  echo "--- seriale ($1) ---"; cat "$2"; echo
}
run coreduo build/i686_serial.log build/i686_screen.ppm
NIC=rtl8139 run coreduo build/i686_again.log
run pentium3 build/i686_old.log
DISCO=$SATA run coreduo build/i686_sata.log
DISCO=$SATA run coreduo build/i686_sata2.log
fail=0
check() { if grep -q "$2" "$1"; then echo "OK      $2"; else echo "FALLITO $2"; fail=1; fi; }
check build/i686_serial.log "kernel i686 avviato"
check build/i686_serial.log "\[ok\] paging PAE con NX"
check build/i686_serial.log "\[ok\] eccezioni"
check build/i686_serial.log "\[ok\] heap"
check build/i686_serial.log "\[ok\] framebuffer"
check build/i686_serial.log "\[ok\] monolite"
check build/i686_serial.log "\[ok\] timer"
check build/i686_serial.log "\[ok\] app in ring 3"
check build/i686_serial.log "\[ok\] app cattive fermate"
check build/i686_serial.log "\[ok\] primo fotogramma"
check build/i686_serial.log "\[ok\] tasto 00000061"
check build/i686_serial.log "pronto"
check build/i686_serial.log "\[ok\] disco: file system creato"
check build/i686_again.log "\[ok\] disco: file system montato"
check build/i686_sata.log "\[ok\] disco: file system creato"
check build/i686_sata2.log "\[ok\] disco: file system montato"
check build/i686_serial.log "\[ok\] rete: indirizzo"
check build/i686_again.log "\[ok\] rtl8139: nella corazza"
check build/i686_serial.log "\[ok\] audio HDA"
check build/i686_old.log "CPU NON SUPPORTATA"
exit $fail
