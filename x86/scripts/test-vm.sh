#!/usr/bin/env bash
# La macchina virtuale in QEMU, che finge AMD-V (`-cpu qemu64,+svm,+npt`): HaikuOS avvia un Linux vero fino
# alla shell e le scrive un comando. Uso: test-vm.sh [vmlinuz] [busybox statico]. Senza argomenti prende
# /boot/vmlinuz e /bin/busybox. Lascia in build/ il kernel di prova: poi rifare build.sh.
set -uo pipefail
kernel=$(realpath "${1:-$(ls /boot/vmlinuz-* | tail -1)}") busybox=$(realpath "${2:-/bin/busybox}")
cd "$(dirname "$0")/.."
(cd ../apps/vm && RUSTC_BOOTSTRAP=1 cargo build -q --release) || exit 1
KERNEL_FEATURES=vm-prova scripts/build.sh >/dev/null 2>&1 || exit 1
r=build/vm-initrd; rm -rf $r; mkdir -p $r/bin $r/proc $r/dev
cp "$busybox" $r/bin/busybox
printf '#!/bin/busybox sh\nb=/bin/busybox\n$b mount -t proc p /proc\n$b mount -t devtmpfs d /dev\necho "ospite pronto: $($b uname -sr)"\nexec $b sh </dev/ttyS0 >/dev/ttyS0 2>&1\n' > $r/init
chmod +x $r/init
(cd $r && find . | cpio -o -H newc -R 0:0 2>/dev/null | gzip -9) > build/vm-initrd.gz
printf 'echo memoria $((6*7)); /bin/busybox grep MemTotal /proc/meminfo; /bin/busybox reboot -f\n' > build/vm-comando
rm -f build/vm.log
timeout 420 qemu-system-x86_64 -cpu qemu64,+svm,+npt -snapshot -drive file=build/haikuos.img,format=raw,if=ide -m 2G \
  -display none -no-reboot -serial file:build/vm.log \
  -fw_cfg name=opt/prova/vm-gestore,file=../apps/vm/target/x86_64-scrivania/release/vm \
  -fw_cfg name=opt/prova/vm-kernel,file="$kernel" -fw_cfg name=opt/prova/vm-initrd,file=build/vm-initrd.gz \
  -fw_cfg name=opt/prova/vm-comando,file=build/vm-comando >/dev/null 2>&1 &
pid=$!
for _ in $(seq 1 800); do grep -aqF -e "[vm] prova finita" -e PANIC build/vm.log 2>/dev/null && break; sleep 0.5; done
kill $pid 2>/dev/null; wait $pid 2>/dev/null
grep -a -E "^\[vm\]|PANIC|ECCEZIONE|sandbox" build/vm.log | grep -a -E "ospite|memoria|MemTotal|prova|parte|fermato|PANIC|ECCEZIONE|sandbox|Linux version"
grep -aqF "[vm] memoria 42" build/vm.log && grep -aq "^\[vm\] MemTotal" build/vm.log
