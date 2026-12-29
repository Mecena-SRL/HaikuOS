#!/usr/bin/env bash
# IOMMU e porte hotplug dopo la sospensione S3 (docs/thunderbolt-usb4.md): i registri VT-d tornano
# azzerati, il kernel li riaccende prima dei driver, e un disco NVMe interno scrive e rilegge ancora.
set -uo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"
mkdir -p build
KERNEL_FEATURES="iommu prova-s3" bash scripts/build.sh >build/iommu-s3-build.log 2>&1 || { tail -20 build/iommu-s3-build.log; exit 1; }
L=build/iommu-s3.log; rm -f $L build/iommu-s3.sock build/iommu-s3.img
truncate -s 64M build/iommu-s3.img; python3 scripts/blk-area.py build/iommu-s3.img 2048 >/dev/null
timeout 200 qemu-system-x86_64 -M q35 -device intel-iommu -smp 2 -m 512M -display none -device VGA,vgamem_mb=64 -no-reboot -snapshot \
  -global ICH9-LPC.acpi-pci-hotplug-with-bridge-support=off -device pcie-root-port,id=rp1,chassis=1,slot=1 \
  -drive file=build/haikuos.img,format=raw,if=none,id=b -device ide-hd,drive=b,bus=ide.0,bootindex=0 \
  -drive file=build/iommu-s3.img,format=raw,if=none,id=d0 -device nvme,serial=s3,drive=d0 \
  -serial file:$L -qmp unix:build/iommu-s3.sock,server=on,wait=off &
q=$!
python3 - build/iommu-s3.sock $L <<'PY'
import json, socket, sys, time
for _ in range(100):
    try: s = socket.socket(socket.AF_UNIX); s.connect(sys.argv[1]); break
    except OSError: time.sleep(0.1)
f = s.makefile("rw"); f.readline()
def cmd(c):
    f.write(json.dumps({"execute": c}) + "\n"); f.flush()
    while True:
        r = json.loads(f.readline())
        if "return" in r or "error" in r: return r.get("return")
cmd("qmp_capabilities")
for _ in range(1500):
    if cmd("query-status")["status"] == "suspended": time.sleep(1); cmd("system_wakeup"); break
    time.sleep(0.1)
for _ in range(300):
    t = open(sys.argv[2], "rb").read().partition("risveglio da S3".encode())[2]
    if b"verifica ok" in t or b"PANIC" in t: break
    time.sleep(0.1)
PY
kill $q 2>/dev/null; wait $q 2>/dev/null
grep -aE "IOMMU|hotplug|S3|area di prova" $L
fail=0
check() { if grep -qaF -- "$1" "$2"; then echo "OK    $1"; else echo "FALLITO $1"; fail=1; fi; }
check "DMA esterno: IOMMU attiva" $L
check "[ok] IOMMU: ripristinata dopo S3" $L
check "[ok] PCIe: finestra ECAM riaccesa dopo S3" $L
sed '1,/risveglio da S3/d' $L > build/iommu-s3-dopo.log
check "verifica ok" build/iommu-s3-dopo.log
if grep -qaE "PANIC|ECCEZIONE\]" $L; then echo "FALLITO eccezione"; fail=1; fi
bash scripts/build.sh >/dev/null 2>&1 || fail=1
exit $fail
