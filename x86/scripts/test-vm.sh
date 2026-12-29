#!/usr/bin/env bash
# La macchina virtuale su un processore finto: HaikuOS avvia da un'immagine ISO un Linux vero fino alla
# shell, che legge il disco virtuale. AMD-V in QEMU (`-cpu qemu64,+svm,+npt`); VT-x in Bochs, se `BOCHS` è il suo eseguibile
# (QEMU non lo finge; Bochs va compilato con `--enable-vmx=2 --enable-x86-64 --enable-avx --enable-evex`).
# Uso: [BOCHS=...] test-vm.sh [vmlinuz] [busybox statico] [psmouse.ko: con FINESTRA=1 prova anche il mouse]. Senza argomenti prende /boot/vmlinuz e
# /bin/busybox. Con `FINESTRA=1` l'immagine si apre dalla scrivania, nella finestra «Macchina virtuale», si
# scrive un comando e si fotografa (build/vm-finestra.png). Lascia in build/ il kernel di prova: poi rifare build.sh.
set -uo pipefail
kernel=$(realpath "${1:-$(ls /boot/vmlinuz-* | tail -1)}") busybox=$(realpath "${2:-/bin/busybox}")
topo=${3:+$(realpath "$3")}
cd "$(dirname "$0")/.."
(cd ../apps/vm && RUSTC_BOOTSTRAP=1 cargo build -q --release) || exit 1
cp ../apps/vm/target/x86_64-scrivania/release/vm ../apps/bin/vm-x86_64.elf
KERNEL_FEATURES=vm-prova scripts/build.sh >build/vm-build.log 2>&1 || { grep -A12 "^error" build/vm-build.log; exit 1; }
r=build/vm-initrd; rm -rf $r; mkdir -p $r/bin $r/proc $r/dev
cp "$busybox" $r/bin/busybox
printf '#!/bin/busybox sh\nb=/bin/busybox\n$b mount -t proc p /proc\n$b mount -t devtmpfs d /dev\necho "ospite pronto: $($b uname -sr)"\nexec $b sh </dev/ttyS0 >/dev/ttyS0 2>&1\n' > $r/init
# Nella finestra la shell sta sullo schermo, non sulla seriale.
[ -n "${FINESTRA:-}" ] && sed -i 's|</dev/ttyS0 >/dev/ttyS0|</dev/tty0 >/dev/tty0|' $r/init
if [ -n "${FINESTRA:-}" ] && [ -n "$topo" ]; then
  # Gli spostamenti che l'ospite riceve, scritti sullo schermo.
  cp "$topo" $r/psmouse.ko
  printf '$b insmod /psmouse.ko; $b hexdump -v -e %s /dev/input/mice >/dev/tty0 &\n' "'3/1 \"%02x \" \"\\n\"'" > build/vm-topo
  sed -i '/^echo/r build/vm-topo' $r/init
fi
# Nella finestra si prova anche la rete: indirizzo dal router finto, poi una pagina servita qui.
[ -n "${FINESTRA:-}" ] && printf '%s\n' '$b ip link set eth0 up; $b udhcpc -i eth0 -n -q -s /bin/true; $b ip addr add 10.0.3.15/24 dev eth0; $b ip route add default via 10.0.3.2' \
  '$b wget -qO- http://10.0.2.2:8765/ciao' > build/vm-rete && sed -i '/^echo/r build/vm-rete' $r/init
chmod +x $r/init
# Un'ISO come quelle vere: kernel, initrd e il `grub.cfg` che li nomina.
i=build/vm-iso-dir; rm -rf $i; mkdir -p $i/boot/grub $i/casper
cp "$kernel" $i/casper/vmlinuz
(cd $r && find . | cpio -o -H newc -R 0:0 2>/dev/null | gzip -9) > $i/casper/initrd
printf 'menuentry "prova" {\n  linux /casper/vmlinuz dalla_iso=1 quiet\n  initrd /casper/initrd\n}\n' > $i/boot/grub/grub.cfg
xorriso -as mkisofs -quiet -J -R -o build/vm.iso $i || exit 1
printf 'echo memoria $((6*7)); /bin/busybox grep -o dalla_iso=1 /proc/cmdline; echo disco $(/bin/busybox dd if=/dev/vda bs=1 skip=32769 count=5); /bin/busybox reboot -f\n' > build/vm-comando
file=(build/vm.iso build/vm-comando)
rm -f build/vm.log
if [ -n "${FINESTRA:-}" ]; then
  rm -f build/vm-qmp.sock
  mkdir -p build/vm-web; echo "rete-ok dal banco di prova" > build/vm-web/ciao
  python3 -I -m http.server 8765 --bind 127.0.0.1 --directory build/vm-web >build/vm-web.log 2>&1 &
  web=$!
  timeout 900 qemu-system-x86_64 -cpu qemu64,+svm,+npt -snapshot -drive file=build/haikuos.img,format=raw,if=ide -m 2G -display none -no-reboot \
    -serial file:build/vm.log -qmp unix:build/vm-qmp.sock,server,nowait -vga std -netdev user,id=n -device e1000,netdev=n -fw_cfg name=opt/prova/scarica-iso,file=build/vm.iso >/dev/null 2>&1 &
  pid=$!
  for _ in $(seq 1 400); do grep -aqF -e "scrivania configurata" -e PANIC build/vm.log 2>/dev/null && break; sleep 0.5; done
  python3 - <<'P'
import json, socket, time
s = socket.socket(socket.AF_UNIX); s.connect("build/vm-qmp.sock"); f = s.makefile("rw"); f.readline()
def cmd(c, a=None):
    f.write(json.dumps({"execute": c, **({"arguments": a} if a else {})}) + "\n"); f.flush()
    while "return" not in (r := json.loads(f.readline())) and "error" not in r: pass
def key(*k): cmd("send-key", {"keys": [{"type": "qcode", "data": x} for x in k]}); time.sleep(0.4)
def shot(n):
    cmd("screendump", {"filename": f"build/{n}.ppm"})
    from PIL import Image
    Image.open(f"build/{n}.ppm").save(f"build/{n}.png")
cmd("qmp_capabilities"); time.sleep(6); [key(c) for c in "prova"]; key("ret"); time.sleep(8)  # accesso
key("meta_l"); time.sleep(2); [key(c) for c in "prova"]; time.sleep(2); shot("vm-cerca"); key("down"); key("ret")
time.sleep(90); shot("vm-avvio"); time.sleep(90)
[key({" ": "spc", "-": "minus"}.get(c, c)) for c in "uname -a"]; key("ret"); time.sleep(20)
def rel(x, y): cmd("input-send-event", {"events": [{"type": "rel", "data": {"axis": a, "value": v}} for a, v in (("x", x), ("y", y))]}); time.sleep(1)
[rel(20, 10) for _ in range(5)]; time.sleep(8); shot("vm-finestra")
P
  kill $pid $web; wait $pid 2>/dev/null
  cat build/vm-web.log
  grep -a -E "PANIC|ECCEZIONE|sandbox|\[vm\]" build/vm.log | grep -a -v "app fermata: vettore 1[34] rip=0x0000008000000000" | tail -5
  exit 0
fi
if [ -z "${BOCHS:-}" ]; then
  timeout 420 qemu-system-x86_64 -cpu qemu64,+svm,+npt -snapshot -drive file=build/haikuos.img,format=raw,if=ide -m 2G \
    -display none -no-reboot -serial file:build/vm.log \
    -fw_cfg name=opt/prova/vm-iso,file="${file[0]}" -fw_cfg name=opt/prova/vm-comando,file="${file[1]}" >/dev/null 2>&1 &
  attesa=800
else
  # Niente fw_cfg in Bochs: i file stanno sul secondo disco (`hv::dal_disco`).
  python3 - "${file[@]}" <<'P'
import struct, sys
f = [open(p, "rb").read() for p in sys.argv[1:]]
d = (b"HVDISCO1" + struct.pack("<2I", *map(len, f))).ljust(512, b"\0")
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
