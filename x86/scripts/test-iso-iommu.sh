#!/usr/bin/env bash
# La protezione DMA accesa di serie, con l'immagine vera (build/haikuos.iso, mkiso.sh):
# da GRUB fino alla scrivania con la IOMMU accesa, poi un SSD NVMe inserito e tolto a caldo.
# Uso: test-iso-iommu.sh [bios|uefi|amd|spenta] (amd: BIOS con IOMMU AMD; spenta: la voce «senza protezione DMA»). UEFI richiede ovmf.
set -uo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"
fail=0
[ $# -gt 0 ] || set -- bios uefi amd spenta
one() {
  local fw=$1 L K N bios unit=intel-iommu q
  [ $fw = amd ] && unit=amd-iommu
  L=build/iso-iommu-$fw.log; K=build/iso-iommu-$fw.sock; N=build/iso-iommu-$fw.img; rm -f $L $K
  head -c 16M /dev/urandom >$N; sha256sum <$N >$N.sum
  bios=(); [ $fw = uefi ] && bios=(-bios /usr/share/ovmf/OVMF.fd)
  timeout 280 qemu-system-x86_64 -M q35 ${bios[@]+"${bios[@]}"} -device $unit -smp 2 -m 1G -display none -device VGA,vgamem_mb=64 -no-reboot \
    -global ICH9-LPC.acpi-pci-hotplug-with-bridge-support=off -device pcie-root-port,id=rp1,chassis=1,slot=1 \
    -blockdev driver=file,node-name=nf,filename=$N -blockdev driver=raw,node-name=nv,file=nf \
    -cdrom build/haikuos.iso -serial file:$L -qmp unix:$K,server=on,wait=off 2>build/iso-iommu-$fw.err &
  q=$!
  python3 - $K $L build/iso-iommu-$fw.png <<'PY'
import json, socket, sys, time
for _ in range(100):
    try: s = socket.socket(socket.AF_UNIX); s.connect(sys.argv[1]); break
    except OSError: time.sleep(0.1)
f = s.makefile("rw"); f.readline()
def cmd(c, **a):
    f.write(json.dumps({"execute": c, "arguments": a}) + "\n"); f.flush()
    while True:
        r = json.loads(f.readline())
        if "event" in r: continue
        if "error" in r: print("QMP", c, r["error"]["desc"])
        return
def text(): return open(sys.argv[2], "rb").read()
def wait(p, secs):
    for _ in range(secs * 5):
        t = text()
        if p in t: return True
        if b"[PANIC]" in t: return False
        time.sleep(0.2)
    return False
def key(k): cmd("send-key", keys=[{"type": "qcode", "data": k}]); time.sleep(0.4)
cmd("qmp_capabilities")
# Di serie parte la prima voce. Il menu di GRUB esce anche sulla seriale: «senza protezione DMA» è la terza.
if "spenta" in sys.argv[1] and wait(b"protezione DMA", 60):
    key("down"); key("down"); key("ret")
# Si esce dall'installazione: la prova vale nel ciclo della scrivania.
if wait("installazione aperta".encode(), 200):
    time.sleep(3); key("esc")
if wait("installazione chiusa".encode(), 30):
    time.sleep(8)
    cmd("device_add", driver="nvme", id="ext0", serial="esterno", drive="nv", bus="rp1")
    if wait(b"BLOCCATO" if "spenta" in sys.argv[1] else b"[ok] disco esterno", 30):
        time.sleep(3); cmd("screendump", filename=sys.argv[3], format="png")
        cmd("device_del", id="ext0"); wait(b"slot vuoto", 30); time.sleep(1)
cmd("quit")
PY
  wait $q
}
for fw in "$@"; do one $fw & done
wait
for fw in "$@"; do
  L=build/iso-iommu-$fw.log; N=build/iso-iommu-$fw.img
  echo "--- $fw ---"; grep -aE "IOMMU|hotplug|esterno|Thunder|PANIC|ECCEZ" $L
  if [ $fw = spenta ]; then # chi arriva dopo resta bloccato
    grep -qa "BLOCCATO, senza IOMMU sicura" $L && ! grep -qaE "\[ok\] IOMMU|disco esterno est|PANIC" $L && echo "OK    voce senza protezione: SSD bloccato" || { echo "FALLITO voce senza protezione"; fail=1; }
    continue
  fi
  for p in "[ok] IOMMU: " "DMA esterno: IOMMU attiva" "[ok] installazione chiusa" "[ok] disco esterno" "driver fermo, finestre revocate 1" "slot vuoto"; do
    if grep -qaF -- "$p" $L; then echo "OK    $p"; else echo "FALLITO $p"; fail=1; fi
  done
  if grep -qaE "PANIC|ECCEZIONE\]|ancora in uso" $L; then echo "FALLITO errori nel log"; fail=1; fi
  if [ "$(cat $N.sum)" == "$(sha256sum <$N)" ]; then echo "OK    il disco esterno non è stato scritto"; else echo "FALLITO disco esterno scritto"; fail=1; fi
done
exit $fail
