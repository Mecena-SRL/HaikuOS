#!/usr/bin/env bash
# File troppo grandi per il pacco (kernel/src/grandi.rs): letti dalla chiavetta USB, copiati sul disco
# dall'installer e riletti da lì; un byte cambiato sulla chiavetta si vede. Fa lui la ISO di prova
# (dopo, per le altre prove, rifare mkiso.sh). Requisiti come test-installer.sh.
set -uo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"
mkdir -p build/prova-grandi
python3 -c 'import random; open("build/prova-grandi/prova.bin","wb").write(random.Random(1).randbytes((10<<20)+1))'
KERNEL_FEATURES=prova-grandi HAIKU_GRANDI=build/prova-grandi HAIKU_GRANDI_LISTA=../sistema/grandi-prova.txt \
    bash scripts/mkiso.sh >build/grandi-iso.log 2>&1 || { tail -20 build/grandi-iso.log; exit 1; }
D=build/grandi-disk.img U=build/grandi-usb.iso
USB="-device qemu-xhci -drive if=none,id=u,file=$U,format=raw -device usb-storage,drive=u,bootindex=0"
rm -f "$D"; truncate -s 4G "$D"; cp build/haikuos.iso $U
run() { local log=$1 p; shift; rm -f "$log"
    qemu-system-x86_64 -m 512M -display none -no-reboot -serial file:"$log" "$@" >/dev/null 2>&1 & p=$!
    for _ in $(seq 120); do grep -qa "scrivania pronta" "$log" 2>/dev/null && break; sleep 1; done
    kill $p 2>/dev/null; wait $p 2>/dev/null; }
fail=0
esito() { if grep -qa "$2" "build/$1.log"; then echo "OK    $3"; else echo "FALLITO $3"; grep -a grandi "build/$1.log"; fail=1; fi; }
QEMU_DRIVES="$USB -drive file=$D,format=raw,if=ide,index=0,media=disk" python3 scripts/qemu-ui.py build/grandi-inst.log \
    wait:"installazione aperta" sleep:2 key:ret sleep:1 key:down sleep:1 key:ret sleep:1 key:ret sleep:1 \
    type:ivan key:tab type:segreta key:tab type:segreta sleep:1 key:ret sleep:1 shot:build/grandi-conferma.ppm \
    key:ret wait:"installazione: fatto" || { tail -20 build/grandi-inst.log; exit 1; }
esito grandi-inst "grandi: prova.bin 10485761 byte dalla chiavetta" "letto dalla chiavetta USB"
esito grandi-inst "grandi: prova.bin copiato sul disco" "copiato dall'installer"
run build/grandi-disco.log -drive file="$D",format=raw,snapshot=on
esito grandi-disco "grandi: prova.bin 10485761 byte dal volume" "disco installato: letto dal volume"
# Un byte cambiato a metà del file sulla chiavetta: il kernel non lo deve accettare.
python3 - $U build/prova-grandi/prova.bin <<'PY'
import mmap, sys
with open(sys.argv[1], "r+b") as f:
    m = mmap.mmap(f.fileno(), 0)
    at = m.find(open(sys.argv[2], "rb").read()[5 << 20:(5 << 20) + 64])
    assert at > 0
    m[at] ^= 1
PY
run build/grandi-rotto.log $USB
esito grandi-rotto "grandi: prova.bin rovinato" "file rovinato riconosciuto"
rm -f "$D" "$U"
exit $fail
