#!/usr/bin/env bash
# HaikuOS installato su un SSD esterno, con la protezione DMA accesa di serie (docs/thunderbolt-usb4.md §4). L'installer vero lo
# scrive dalla ISO; poi l'SSD sta dietro una porta rivolta all'esterno, accanto a un disco interno vuoto:
#  intel (UEFI), amd (BIOS)) dal menu di GRUB alla scrivania: il pool si monta dalla sua finestra, e il disco
#    di sistema non si stacca a comando;
#  niente) senza IOMMU: il disco vale come interno, con un avviso, e il disco vuoto resta vuoto;
#  conta) due avvii interrotti: al terzo GRUB spegne la protezione e il sistema avvisa; poi la si riaccende dal menu;
#  s3) sospensione: il disco torna e il file system scrive ancora.
# Requisiti: quelli di test-installer.sh. Prima scripts/mkiso.sh.
set -uo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"
D=build/esterno.img
rm -f $D; truncate -s 4G $D
QEMU_DRIVES="-cdrom build/haikuos.iso -drive file=$D,format=raw,if=ide,index=0,media=disk" \
python3 scripts/qemu-ui.py build/esterno-installa.log wait:"installazione aperta" sleep:2 key:ret sleep:1 key:down sleep:1 key:ret sleep:1 \
    key:ret sleep:1 type:ivan key:tab type:segreta key:tab type:segreta sleep:1 key:ret sleep:1 \
    key:ret wait:"installazione: fatto" sleep:1 || { tail -20 build/esterno-installa.log; exit 1; }
python3 scripts/porte-esterne.py build/esterno.aml 4
P=$(sgdisk -i3 $D | awk '/unique GUID/{print $4}'); echo "partizione di avvio: $P"
[ -n "$P" ] || exit 1

run() { # nome, IOMMU o niente, evento finale, altre opzioni
  local n=$1 u=$2 last=$3 B=build/esterno-$1; shift 3
  rm -f $B.log $B.sock $B.vuoto; truncate -s 64M $B.vuoto
  timeout 280 qemu-system-x86_64 -machine q35 ${u:+-device $u} -smp 2 -m 1G -acpitable sig=SSDT,data=build/esterno.aml \
    -global ICH9-LPC.acpi-pci-hotplug-with-bridge-support=off -device pcie-root-port,id=rp1,chassis=1,slot=1,addr=4 \
    -drive file=${DISCO:-$D},format=raw,if=none,id=sys,snapshot=${FOTO:-on} -device nvme,id=ssd,serial=sistema,drive=sys,bus=rp1,bootindex=1 \
    -drive file=$B.vuoto,format=raw,if=none,id=v -device nvme,serial=vuoto,drive=v \
    -display none -device VGA,vgamem_mb=64 -no-reboot -serial file:$B.log -qmp unix:$B.sock,server=on,wait=off "$@" >/dev/null 2>$B.err &
  local q=$!
  python3 - $B "$last" <<'PY'
import json, os, socket, sys, time
B, last = sys.argv[1:]
for _ in range(100):
    try: s = socket.socket(socket.AF_UNIX); s.connect(B + ".sock"); break
    except OSError: time.sleep(0.1)
f = s.makefile("rw"); f.readline()
def cmd(c, **a):
    f.write(json.dumps({"execute": c, "arguments": a}) + "\n"); f.flush()
    while True:
        r = json.loads(f.readline())
        if "event" in r: continue
        if "error" in r: print("QMP", c, r["error"]["desc"])
        return r.get("return")
def text(): return open(B + ".log", "rb").read()
def wait(p, secs):
    for _ in range(secs * 5):
        t = text()
        if p.encode() in t: return True
        if b"[PANIC]" in t or b"[ECCEZIONE]" in t: return False
        time.sleep(0.2)
    return False
def key(k): cmd("send-key", keys=[{"type": "qcode", "data": k}]); time.sleep(0.4)
cmd("qmp_capabilities")
if B.endswith("s3"):
    for _ in range(1200):
        if cmd("query-status")["status"] == "suspended": time.sleep(1); cmd("system_wakeup"); break
        time.sleep(0.1)
    wait(last, 60); time.sleep(1)
else:
    # `MENU` = quante voci scendere; di serie parte la prima da sola.
    n = int(os.environ.get("MENU", "0"))
    if n and wait("protezione DMA", 60): [key("down") for _ in range(n)]; key("ret")
    if wait(last, 200):
        time.sleep(2)
        if "intel" in B or "amd" in B: cmd("device_del", id="ssd"); wait("resta acceso", 15); time.sleep(1)
cmd("quit")
PY
  wait $q 2>/dev/null
}
fail=0
check() { if grep -qaF -- "$2" build/esterno-$1.log; then echo "OK    $2"; else echo "FALLITO $1: $2"; fail=1; fi; }
none() { if grep -qaE -- "$2" build/esterno-$1.log; then echo "FALLITO $1: c'è «$2»"; fail=1; else echo "OK    niente «$2»"; fi; }
vuoto() { if cmp -s build/esterno-$1.vuoto <(head -c 64M /dev/zero); then echo "OK    disco vuoto mai scritto"; else echo "FALLITO $1: disco vuoto scritto"; fail=1; fi; }

cp /usr/share/OVMF/OVMF_VARS_4M.fd build/esterno-vars.fd
run intel intel-iommu "scrivania pronta" -drive if=pflash,format=raw,readonly=on,file=/usr/share/OVMF/OVMF_CODE_4M.fd -drive if=pflash,format=raw,file=build/esterno-vars.fd &
run amd amd-iommu "scrivania pronta" &
run niente "" "scrivania pronta" &
wait
# Il conto degli avvii: stesso disco, scritto davvero.
C=build/esterno-conta.img; cp --sparse=always $D $C
A=$(( $(sgdisk -i2 $D | awk '/First sector/{print $3}') * 512 ))
dma() { MTOOLS_SKIP_CHECK=1 mtype -i "$C@@$A" ::/boot/grub/grubenv | grep -a "^haiku_dma=" | cut -d= -f2; }
conta() { DISCO=$C FOTO=off MENU=${3:-0} run $1 intel-iommu "$2"; DMA="$DMA$(dma)/"; }
DMA=
conta conta0 "scrivania pronta"          # sano: il conto resta vuoto
conta conta1 "HaikuOS 0.1"; conta conta2 "HaikuOS 0.1" # interrotti
conta conta3 "scrivania pronta"          # senza protezione
conta conta4 "scrivania pronta" 3        # «riprova la protezione DMA»
rm -f $C
KERNEL_FEATURES="iommu prova-s3" bash scripts/build.sh >build/esterno-build.log 2>&1 || { tail -30 build/esterno-build.log; exit 1; }
printf %s "$P" >build/esterno-guid
run s3 intel-iommu "file system:" -drive file=build/haikuos.img,format=raw,if=none,id=b,snapshot=on -device ide-hd,drive=b,bus=ide.0,bootindex=0 \
  -fw_cfg name=opt/prova/disco,file=build/esterno-guid

for n in intel amd niente conta0 conta3 conta4 s3; do
  echo "--- $n ---"; grep -aE "IOMMU|PCIe:|hotplug|Kintsugi|esterno|di sistema|scrivania pronta|S3|utenti" build/esterno-$n.log
  none $n "PANIC|ECCEZIONE\]|ERRORE\]|ancora in uso"; vuoto $n
done
for n in intel amd s3; do
  check $n "DMA negato dalla IOMMU"; check $n "è il disco da cui è partito il sistema"; check $n "Kintsugi: pool di sistema su est"
  none $n "creato, avvio"
done
for n in intel amd; do
  check $n "utenti caricati da /Library/Accounts"; check $n "c'è il disco di sistema, resta acceso"; none $n "driver fermo"
done
check niente "senza protezione DMA valgono come interni"; check niente "Kintsugi: pool di sistema su nvme"; none niente "disco esterno est|creato, avvio"
if [ "$DMA" = "/1/2/n//" ]; then echo "OK    conto degli avvii: $DMA"; else echo "FALLITO conto degli avvii: $DMA"; fail=1; fi
check conta0 "[ok] IOMMU: "; none conta0 "protezione DMA spenta"
check conta3 "protezione DMA spenta: due avvii di fila"; none conta3 "IOMMU: 1 unità"; check conta3 "utenti caricati da /Library/Accounts"
check conta4 "[ok] IOMMU: "; none conta4 "protezione DMA spenta"
check s3 "disco di sistema ritrovato"; check s3 "file system: scritto e riletto dopo S3"
[ -n "${KEEP:-}" ] || rm -f $D
rm -f build/esterno-*.vuoto build/esterno-vars.fd
bash scripts/build.sh >/dev/null 2>&1 || fail=1
exit $fail
