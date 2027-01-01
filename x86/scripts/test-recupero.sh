#!/usr/bin/env bash
# Recupero d'emergenza (docs/kintsugi.md, `src/rescue.rs`) col kernel vero in QEMU: un disco Kintsugi rovinato, che non si
# monta più, con la casa di una persona chiusa a chiave. All'avvio si chiede la sua password; i file compaiono in
# File sotto «Da recuperare» e si leggono come si aspetta `apps/disks/examples/rovina.rs`; il disco resta com'era.
# Compila con la feature `usb-test`, poi rimette l'immagine normale (non con SENZA_RIFARE=1).
set -uo pipefail
cd "$(dirname "$0")/.."
R=build/recupero; mkdir -p $R
(cd ../apps/disks && cargo run -q --release --locked --example rovina -- "../../x86/$R/disco.img") > $R/attesi.txt 2>/dev/null || { echo "FALLITO immagine"; exit 1; }
KERNEL_FEATURES=usb-test bash scripts/build.sh >$R/build.out 2>&1 || { echo "FALLITO build"; exit 1; }
prima=$(sha256sum < $R/disco.img)
fail=0
QEMU_DRIVES="-drive file=build/haikuos.img,format=raw,if=ide,index=0,media=disk,snapshot=on -drive file=$R/disco.img,format=raw,if=ide,index=1,media=disk" \
python3 scripts/qemu-ui.py $R/seriale.log wait:"aspetto la password di ivan" sleep:1 shot:$R/1-password.ppm type:sbagliata key:ret sleep:1 \
    type:segreta1 key:ret wait:"scrivania pronta" sleep:1 key:ret wait:"[ok] da recuperare" sleep:2 shot:$R/2-scrivania.ppm \
    wait:"recuperato con dei buchi" sleep:1 key:meta_l type:file sleep:1 key:ret sleep:3 shot:$R/3-file.ppm || { tail -25 $R/seriale.log; fail=1; }
while read -r riga; do
    grep -qaF "$riga" $R/seriale.log || { echo "FALLITO manca: $riga"; fail=1; }
done < $R/attesi.txt
[ "$(wc -l < $R/attesi.txt)" -ge 14 ] && [ $fail = 0 ] && echo "OK    $(wc -l < $R/attesi.txt) file recuperati, uguali a quelli attesi"
[ "$prima" = "$(sha256sum < $R/disco.img)" ] && echo "OK    il disco rovinato non è cambiato" || { echo "FALLITO il disco rovinato è cambiato"; fail=1; }
grep -aqF "[PANIC]" $R/seriale.log && { echo "FALLITO panico"; fail=1; }
[ -n "${SENZA_RIFARE:-}" ] || bash scripts/build.sh >$R/build.out 2>&1 || fail=1
exit $fail
