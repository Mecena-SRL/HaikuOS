#!/usr/bin/env bash
# PCIe hotplug e DMA esterno in QEMU (docs/thunderbolt-usb4.md), con il dispositivo `edu`:
#  a) q35 + intel-iommu: inserito a caldo, DMA rifiutato senza finestra, poi concesso, poi revocato;
#  b) stesso kernel senza IOMMU: il dispositivo inserito resta bloccato (fail closed);
#  c) come a), ma con un SSD NVMe: letto e scritto solo attraverso la sua finestra, poi tolto;
#  d) un dock: switch con dentro un SSD NVMe e un controller USB con tastiera, chiavetta e stampante. QEMU non sa
#     inserire uno switch pieno: c'è dall'avvio, e il kernel di prova lo tratta come appena arrivato.
# Ogni scenario: due inserimenti e due rimozioni via QMP (il dock: una rimozione).
set -uo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"
mkdir -p build
KERNEL_FEATURES=iommu,pcie-test bash scripts/build.sh >build/pcie-build.log 2>&1 || { tail -30 build/pcie-build.log; exit 1; }
fail=0
check() { if grep -qF -- "$2" "$1"; then echo "OK    $2"; else echo "FALLITO $2"; fail=1; fi; }

run() { # $1 = log, il resto = opzioni di QEMU
  local L=$1 DEV=$2; shift 2 # $2 = argomenti JSON di device_add
  local K=${L%.log}.sock; rm -f "$L" "$K"
  # Hotplug ACPI spento: si prova quello nativo PCIe.
  timeout 300 qemu-system-x86_64 -machine q35 ${IOMMU:+-device $IOMMU} -smp 2 -m 256M -snapshot \
    -global ICH9-LPC.acpi-pci-hotplug-with-bridge-support=off \
    -device pcie-root-port,id=rp1,chassis=1,slot=1 \
    -drive file=build/haikuos.img,format=raw,if=none,id=d0 -device ide-hd,drive=d0,bus=ide.0 \
    "$@" -display none -no-reboot -serial file:"$L" -qmp unix:$K,server,nowait >/dev/null 2>"${L%.log}.err" &
  local pid=$!
  python3 - "$L" "$K" "$DEV" <<'EOF'
import json, socket, sys, time
log, path, dev = sys.argv[1:]
def text():
    try: return open(log, errors="replace").read()
    except OSError: return ""
def wait(pat, secs):
    end = time.time() + secs
    while time.time() < end:
        t = text()
        if pat in t: return True
        if "[PANIC]" in t or "[ECCEZIONE]" in t: return False
        time.sleep(0.2)
    return False
for _ in range(100):
    try:
        s = socket.socket(socket.AF_UNIX); s.connect(path); break
    except OSError: time.sleep(0.1)
f = s.makefile("rw"); f.readline()
def qmp(cmd, **a):
    f.write(json.dumps({"execute": cmd, "arguments": a}) + "\n"); f.flush()
    while True:
        r = json.loads(f.readline())
        if "event" in r: continue
        if "error" in r: print("QMP", cmd, r["error"]["desc"])
        return
qmp("qmp_capabilities")
for i in (1, 2):
    if not wait(f"[pcie-test] pronto {i}", 200): break
    if dev != "dock": qmp("device_add", id="ext0", bus="rp1", **json.loads(dev))
    if not wait(f"[pcie-test] togli {i}", 60): break
    qmp("device_del", id="ext0")
    if dev == "dock": break
wait("[pcie-test] fine", 60)
EOF
  # L'avvio deve proseguire fino alla scrivania.
  for _ in $(seq 1 120); do grep -qF -e "framebuffer VBE con desktop" -e "[PANIC]" -e "[ECCEZIONE]" "$L" && break; sleep 0.5; done
  kill $pid 2>/dev/null; wait $pid 2>/dev/null
}

# Controlli comuni ai due scenari.
common() {
  local L=$1
  grep -E "pcie|PCIe|hotplug|DMA|prova:|misura" "$L"
  check "$L" "configurazione ECAM"
  check "$L" "eventi MSI-X, ACS attivo, vuota"
  check "$L" "[pcie-test] fine"
  check "$L" "framebuffer VBE con desktop"
  # Il dock c'è dall'avvio: nessun evento di inserimento.
  if [ "$L" != build/pcie-dock.log ] && grep -qF "interrupt hotplug ricevuti: 0" "$L"; then echo "FALLITO nessun interrupt MSI-X"; fail=1; fi
  if grep -qE "PANIC|ECCEZIONE|ERRORE\]" "$L"; then echo "FALLITO errori nel log"; fail=1; fi
}

# I due scenari insieme (dischi in sola lettura per -snapshot).
EDU='{"driver":"edu"}'
# Disco di prova da 64 MB: firma all'inizio, dati casuali altrove (non devono cambiare).
N=build/pcie-nvme.img
head -c 64M /dev/urandom >$N
printf 'HAIKU-ESTERNO-PROVA' | dd of=$N conv=notrunc status=none
D=build/pcie-dock.img; cp $N $D
sums() { { head -c $((16*4096)) $1; tail -c +$((160*4096+1)) $1; } | sha256sum; }
before=$(sums $N)
# Chiavetta: settore 0 con etichetta e firma.
python3 -c "b=bytearray(1<<20); b[3:11]=b'HAIKUUSB'; b[510:512]=b'\x55\xaa'; open('build/pcie-usb.img','wb').write(b)"
IOMMU=intel-iommu run build/pcie-iommu.log "$EDU" &
A=$!
IOMMU= run build/pcie-noiommu.log "$EDU" &
B=$!
IOMMU=intel-iommu run build/pcie-nvme.log '{"driver":"nvme","serial":"esterno","drive":"nv"}' \
  -blockdev driver=file,node-name=nvf,filename=$N -blockdev driver=raw,node-name=nv,file=nvf &
C=$!
wait $A $B
rm -f build/pcie-stampante.sock
python3 scripts/usb-stampante-finta.py build/pcie-stampante.sock build/pcie-stampante >build/pcie-stampante.txt 2>&1 & P=$!
for _ in $(seq 50); do [ -S build/pcie-stampante.sock ] && break; sleep 0.1; done
IOMMU=intel-iommu run build/pcie-dock.log dock \
  -device x3130-upstream,id=ext0,bus=rp1 \
  -device xio3130-downstream,id=dp1,bus=ext0,chassis=2,slot=2 -device xio3130-downstream,id=dp2,bus=ext0,chassis=3,slot=3 \
  -blockdev driver=file,node-name=nvf,filename=$D -blockdev driver=raw,node-name=nv,file=nvf -device nvme,serial=dock,drive=nv,bus=dp1 \
  -device qemu-xhci,id=xh,bus=dp2 -device usb-kbd,bus=xh.0 \
  -blockdev driver=file,node-name=uf,filename=build/pcie-usb.img,read-only=on -blockdev driver=raw,node-name=us,file=uf,read-only=on \
  -device usb-storage,bus=xh.0,drive=us -chardev socket,id=st,path=build/pcie-stampante.sock -device usb-redir,chardev=st,bus=xh.0 &
wait $C $!
kill $P 2>/dev/null
echo "--- a) con IOMMU ---"
common build/pcie-iommu.log
for p in "IOMMU attiva, nessun accesso senza finestra" "microkernel pcie-ext0 nel piano" \
  "[ok] prova: senza finestra DMA rifiutato, guasti di lettura e scrittura registrati" "[ok] prova: con la finestra il DMA passa" \
  "[ok] prova: la memoria fuori finestra resta illeggibile" "[ok] prova: finestra in sola lettura: scrittura rifiutata" \
  "[ok] prova: dopo la revoca di nuovo rifiutato" "driver fermo, finestre revocate 1" "[ok] prova: rimosso, nessuna quota rimasta"; do
  check build/pcie-iommu.log "$p"
done
echo "--- b) senza IOMMU ---"
common build/pcie-noiommu.log
for p in "IOMMU assente o non sicura" "BLOCCATO, senza IOMMU sicura niente DMA e niente driver" \
  "[ok] prova: senza IOMMU bus master spento, DMA rifiutato" "[ok] prova: senza IOMMU nessuna finestra" "[ok] prova: rimosso, nessuna quota rimasta"; do
  check build/pcie-noiommu.log "$p"
done
if grep -qF "nel piano" build/pcie-noiommu.log; then echo "FALLITO driver partito senza IOMMU"; fail=1; fi
echo "--- c) SSD NVMe esterno ---"
common build/pcie-nvme.log
for p in "[ok] disco esterno est0" "[ok] prova: disco esterno in Dischi, firma letta" "[ok] prova: disco esterno: 576 KB scritti, svuotati e riletti" \
  "[ok] prova: disco esterno: lettura oltre la fine rifiutata" "[ok] prova: disco esterno: nessun accesso fuori dalla finestra" \
  "[ok] prova: disco tolto: errore subito, niente più in Dischi" "driver fermo, finestre revocate 1" "[ok] prova: rimosso, nessuna quota rimasta"; do
  check build/pcie-nvme.log "$p"
done
if [ "$before" == "$(sums $N)" ]; then echo "OK    disco: nessun byte cambiato fuori dalla zona scritta"; else echo "FALLITO dati del disco cambiati"; fail=1; fi
written() { python3 - $1 $2 <<'PY'
import sys
f = open(sys.argv[1], "rb"); f.seek(16 * 4096)
b = f.read(144 * 4096)
sys.exit(b != bytes((i // 4096 & 255) ^ (i * 7 & 255) ^ int(sys.argv[2]) for i in range(len(b))))
PY
}
arrived() { if written $1 $2; then echo "OK    disco: i dati scritti sono nel file"; else echo "FALLITO dati non arrivati al file"; fail=1; fi; }
arrived $N 2
echo "--- d) dock ---"
common build/pcie-dock.log
for p in "[ok] disco esterno est" "[ok] USB esterno" "[ok] prova: dock: tastiera USB accesa" "[ok] prova: dock: chiavetta USB letta" "format: PwgRaster" \
  "[ok] prova: dock: nessun accesso USB fuori dalla finestra" "[ok] prova: disco esterno: 576 KB scritti, svuotati e riletti" \
  "[ok] prova: disco tolto: errore subito" "[ok] prova: rimosso, nessuna quota rimasta" "[ok] prova: dock tolto: niente più USB"; do
  check build/pcie-dock.log "$p"
done
if [ "$before" == "$(sums $D)" ]; then echo "OK    dock: nessun byte cambiato fuori dalla zona scritta"; else echo "FALLITO dati del disco nel dock cambiati"; fail=1; fi
arrived $D 1
# Torna all'immagine normale per gli altri test.
bash scripts/build.sh >/dev/null 2>&1 || fail=1
exit $fail
