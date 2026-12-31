#!/usr/bin/env bash
# «Installa HaikuOS» con «Cifra il disco», solo dalla tastiera: il disco nasce cifrato, all'avvio chiede la password
# scelta per l'utente, e l'utente c'è. Requisiti: qemu-system-x86, scripts/mkiso.sh.
set -uo pipefail
cd "$(dirname "$0")/.."
D=build/cifrato.img S=build/screens-cifrato
rm -f "$D"; truncate -s 4G "$D"; mkdir -p "$S"
fail=0
QEMU_DRIVES="-cdrom build/haikuos.iso -drive file=$D,format=raw,if=ide,index=0,media=disk" \
python3 scripts/qemu-ui.py build/cifrato-1.log wait:"installazione aperta" sleep:2 key:ret sleep:1 key:down sleep:1 key:ret sleep:1 \
    key:ret sleep:1 type:ivan key:tab type:segreta1 key:tab type:segreta1 key:tab key:spc sleep:1 shot:$S/1-tu.ppm key:ret sleep:1 \
    key:ret wait:"installazione: fatto" sleep:1 shot:$S/2-chiave.ppm || { tail -20 build/cifrato-1.log; exit 1; }
QEMU_DRIVES="-drive file=$D,format=raw,if=ide,index=0,media=disk,snapshot=on" \
python3 scripts/qemu-ui.py build/cifrato-2.log wait:"aspetto la password" sleep:2 shot:$S/3-avvio.ppm type:segreta1 key:ret wait:"scrivania pronta" \
    sleep:1 shot:$S/4-scrivania.ppm || { tail -20 build/cifrato-2.log; fail=1; }
for t in "Kintsugi: pool di sistema su" "utenti caricati da /Library/Accounts"; do
    grep -qaF "$t" build/cifrato-2.log && echo "OK    $t" || { echo "FALLITO $t"; fail=1; }
done
grep -qaE "PANIC|ERRORE" build/cifrato-[12].log && { grep -aE "PANIC|ERRORE" build/cifrato-[12].log; fail=1; }
# Con la protezione DMA accesa: spento davanti alla password, il conto degli avvii falliti (grub.cfg) resta vuoto.
QEMU_DRIVES="-machine q35 -device intel-iommu -device pcie-root-port,id=rp1,chassis=1,slot=1 -drive file=$D,format=raw,if=none,id=d -device ide-hd,drive=d,bus=ide.0" \
python3 scripts/qemu-ui.py build/cifrato-3.log wait:"aspetto la password" sleep:2 || fail=1
E=$(( $(sgdisk -i2 "$D" | awk '/First sector/{print $3}') * 512 ))
conto=$(MTOOLS_SKIP_CHECK=1 mtype -i "$D@@$E" ::/boot/grub/grubenv | grep -a "^haiku_dma=")
grep -qaF "[ok] IOMMU: " build/cifrato-3.log && [ "$conto" = "haiku_dma=" ] && echo "OK    password chiesta con la protezione DMA, conto vuoto" || { echo "FALLITO conto davanti alla password: $conto"; fail=1; }
[ -n "${KEEP:-}" ] || rm -f "$D"
exit $fail
