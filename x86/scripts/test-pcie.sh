#!/usr/bin/env bash
# PCIe hotplug e DMA esterno in QEMU (docs/thunderbolt-usb4.md), con il dispositivo `edu`:
#  a) q35 + intel-iommu: inserito a caldo, DMA rifiutato senza finestra, poi concesso, poi revocato;
#  b) stesso kernel senza IOMMU: il dispositivo inserito resta bloccato (fail closed).
# Ogni scenario: due inserimenti e due rimozioni via QMP.
set -uo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"
mkdir -p build
KERNEL_FEATURES=iommu,pcie-test bash scripts/build.sh >build/pcie-build.log 2>&1 || { tail -30 build/pcie-build.log; exit 1; }
fail=0
check() { if grep -qF -- "$2" "$1"; then echo "OK    $2"; else echo "FALLITO $2"; fail=1; fi; }

run() { # $1 = log, il resto = opzioni di QEMU
  local L=$1; shift
  local K=${L%.log}.sock; rm -f "$L" "$K"
  # Hotplug ACPI spento: si prova quello nativo PCIe.
  timeout 300 qemu-system-x86_64 -machine q35 "$@" -smp 2 -m 256M -snapshot \
    -global ICH9-LPC.acpi-pci-hotplug-with-bridge-support=off \
    -device pcie-root-port,id=rp1,chassis=1,slot=1 \
    -drive file=build/haikuos.img,format=raw,if=none,id=d0 -device ide-hd,drive=d0,bus=ide.0 \
    -display none -no-reboot -serial file:"$L" -qmp unix:$K,server,nowait >/dev/null 2>"${L%.log}.err" &
  local pid=$!
  python3 - "$L" "$K" <<'EOF'
import json, socket, sys, time
log, path = sys.argv[1:]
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
    qmp("device_add", driver="edu", id="ext0", bus="rp1")
    if not wait(f"[pcie-test] togli {i}", 60): break
    qmp("device_del", id="ext0")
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
  if grep -qF "interrupt hotplug ricevuti: 0" "$L"; then echo "FALLITO nessun interrupt MSI-X"; fail=1; fi
  if grep -qE "PANIC|ECCEZIONE|ERRORE\] prova" "$L"; then echo "FALLITO errori nel log"; fail=1; fi
}

# I due scenari insieme (dischi in sola lettura per -snapshot).
run build/pcie-iommu.log -device intel-iommu &
A=$!
run build/pcie-noiommu.log &
B=$!
wait $A $B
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
# Torna all'immagine normale per gli altri test.
bash scripts/build.sh >/dev/null 2>&1 || fail=1
exit $fail
