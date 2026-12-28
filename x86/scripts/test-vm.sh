#!/usr/bin/env bash
# La macchina virtuale su un processore finto: HaikuOS avvia da un'immagine ISO un Linux vero fino alla
# shell, che legge il disco virtuale. AMD-V in QEMU (`-cpu qemu64,+svm,+npt`); VT-x in Bochs, se `BOCHS` è il suo eseguibile
# (QEMU non lo finge; Bochs va compilato con `--enable-vmx=2 --enable-x86-64 --enable-avx --enable-evex`).
# Uso: [BOCHS=...] test-vm.sh [vmlinuz] [busybox statico]. Senza argomenti prende /boot/vmlinuz e
# /bin/busybox. Lascia in build/ il kernel di prova: poi rifare build.sh.
set -uo pipefail
kernel=$(realpath "${1:-$(ls /boot/vmlinuz-* | tail -1)}") busybox=$(realpath "${2:-/bin/busybox}")
cd "$(dirname "$0")/.."
(cd ../apps/vm && RUSTC_BOOTSTRAP=1 cargo build -q --release) || exit 1
KERNEL_FEATURES=vm-prova scripts/build.sh >/dev/null 2>&1 || exit 1
r=build/vm-initrd; rm -rf $r; mkdir -p $r/bin $r/proc $r/dev
cp "$busybox" $r/bin/busybox
printf '#!/bin/busybox sh\nb=/bin/busybox\n$b mount -t proc p /proc\n$b mount -t devtmpfs d /dev\necho "ospite pronto: $($b uname -sr)"\nexec $b sh </dev/ttyS0 >/dev/ttyS0 2>&1\n' > $r/init
chmod +x $r/init
# Un'ISO come quelle vere: kernel, initrd e il `grub.cfg` che li nomina.
i=build/vm-iso-dir; rm -rf $i; mkdir -p $i/boot/grub $i/casper
cp "$kernel" $i/casper/vmlinuz
(cd $r && find . | cpio -o -H newc -R 0:0 2>/dev/null | gzip -9) > $i/casper/initrd
printf 'menuentry "prova" {\n  linux /casper/vmlinuz dalla_iso=1 quiet\n  initrd /casper/initrd\n}\n' > $i/boot/grub/grub.cfg
xorriso -as mkisofs -quiet -J -R -o build/vm.iso $i || exit 1
printf 'echo memoria $((6*7)); /bin/busybox grep -o dalla_iso=1 /proc/cmdline; echo disco $(/bin/busybox dd if=/dev/vda bs=1 skip=32769 count=5); /bin/busybox reboot -f\n' > build/vm-comando
file=(../apps/vm/target/x86_64-scrivania/release/vm build/vm.iso build/vm-comando)
rm -f build/vm.log
if [ -z "${BOCHS:-}" ]; then
  timeout 420 qemu-system-x86_64 -cpu qemu64,+svm,+npt -snapshot -drive file=build/haikuos.img,format=raw,if=ide -m 2G \
    -display none -no-reboot -serial file:build/vm.log \
    -fw_cfg name=opt/prova/vm-gestore,file="${file[0]}" -fw_cfg name=opt/prova/vm-iso,file="${file[1]}" \
    -fw_cfg name=opt/prova/vm-comando,file="${file[2]}" >/dev/null 2>&1 &
  attesa=800
else
  # Niente fw_cfg in Bochs: i file stanno sul secondo disco (`hv::dal_disco`).
  python3 - "${file[@]}" <<'P'
import struct, sys
f = [open(p, "rb").read() for p in sys.argv[1:]]
d = (b"HVDISCO1" + struct.pack("<3I", *map(len, f))).ljust(512, b"\0")
d += b"".join(x.ljust((len(x) + 511) // 512 * 512, b"\0") for x in f)
open("build/vm-disco.img", "wb").write(d.ljust(64 << 20, b"\0"))
P
  rm -f build/vm-*.img.lock
  cp build/haikuos.img build/vm-bochs.img
  share=$(dirname "$(dirname "$(realpath "$BOCHS")")")
  bios=$(dirname "$(realpath "$BOCHS")")/bios
  [ -d "$bios" ] || bios=$share/share/bochs
  cat > build/bochsrc <<C
megs: 2048
cpu: model=corei7_skylake_x, ips=100000000, reset_on_triple_fault=0
romimage: file=$bios/BIOS-bochs-latest
vgaromimage: file=$bios/VGABIOS-lgpl-latest.bin
ata0: enabled=1, ioaddr1=0x1f0, ioaddr2=0x3f0, irq=14
ata0-master: type=disk, path=build/vm-bochs.img, mode=flat, translation=lba
ata0-slave: type=disk, path=build/vm-disco.img, mode=flat, translation=lba
boot: disk
com1: enabled=1, mode=file, dev=build/vm.log
display_library: nogui
clock: sync=none
log: build/bochs.log
panic: action=fatal
C
  timeout 1800 "$BOCHS" -q -f build/bochsrc </dev/null >/dev/null 2>&1 &
  attesa=3600
fi
pid=$!
for _ in $(seq 1 $attesa); do
  grep -aqF -e "[vm] prova finita" -e PANIC build/vm.log 2>/dev/null && break
  kill -0 $pid 2>/dev/null || break
  sleep 0.5
done
kill $pid 2>/dev/null; wait $pid 2>/dev/null
grep -a -E "^\[vm\]|PANIC|ECCEZIONE|sandbox" build/vm.log | grep -a -E "ospite|memoria|disco|dalla_iso|prova|parte|fermato|PANIC|ECCEZIONE|sandbox|Linux version"
grep -aqF "[vm] memoria 42" build/vm.log && grep -aqF "[vm] dalla_iso=1" build/vm.log && grep -aqF "[vm] disco CD001" build/vm.log
