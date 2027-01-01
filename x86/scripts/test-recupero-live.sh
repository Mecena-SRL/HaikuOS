#!/usr/bin/env bash
# «Recupera i file» dalla chiavetta live (docs/kintsugi.md), col kernel vero in QEMU: un disco rovinato che non si monta
# più, e uno sano ma cifrato, come quando si rompe il computer. I file compaiono in File e si leggono come si
# aspetta `apps/disks/examples/rovina.rs`; i dischi restano com'erano. Compila la ISO con la feature `usb-test`
# (con SENZA_RIFARE=1 usa quella che c'è, che deve averla).
set -uo pipefail
cd "$(dirname "$0")/.."
R=build/recupero-live; mkdir -p $R
for m in rovinato cifrato; do
    (cd ../apps/disks && cargo run -q --release --locked --example rovina -- "../../x86/$R/$m.img" $m) > $R/$m.txt 2>/dev/null || { echo "FALLITO immagine $m"; exit 1; }
done
[ -n "${SENZA_RIFARE:-}" ] || KERNEL_FEATURES=usb-test bash scripts/mkiso.sh >$R/build.out 2>&1 || { echo "FALLITO ISO"; tail -5 $R/build.out; exit 1; }
fail=0
prova() { # $1 = disco, $2 = ciò che si aspetta dopo R, poi i passi fino alla scrivania
    local m=$1 attesa=$2 prima L=$R/$1.log; shift 2
    prima=$(sha256sum < $R/$m.img)
    QEMU_DRIVES="-boot d -cdrom build/haikuos.iso -drive file=$R/$m.img,format=raw,if=ide,index=0,media=disk" \
    python3 scripts/qemu-ui.py $L wait:"installazione aperta" sleep:2 shot:$R/$m-1.ppm key:r wait:"$attesa" sleep:1 shot:$R/$m-2.ppm "$@" \
        wait:"scrivania pronta" sleep:1 key:ret wait:"[ok] da recuperare" sleep:3 key:meta_l type:file sleep:1 key:ret sleep:3 shot:$R/$m-3.ppm key:f8 sleep:2 key:ret sleep:1 shot:$R/$m-4.ppm \
        || { tail -25 $L; fail=1; }
    while read -r riga; do grep -qaF "$riga" $L || { echo "FALLITO $m, manca: $riga"; fail=1; }; done < $R/$m.txt
    [ "$(wc -l < $R/$m.txt)" -ge 14 ] || { echo "FALLITO $m: troppi pochi file"; fail=1; }
    [ "$prima" = "$(sha256sum < $R/$m.img)" ] && echo "OK    $m: il disco non è cambiato" || { echo "FALLITO $m: il disco è cambiato"; fail=1; }
    ! grep -aqF "[PANIC]" $L || { echo "FALLITO $m: panico"; fail=1; }
}
prova rovinato "aspetto la password di ivan" type:sbagliata key:ret sleep:1 type:segreta1 key:ret
# La password dei dischi si prova anche sulle case: qui è la stessa, e non si chiede due volte.
prova cifrato "aspetto la password (" type:segreta1 key:ret
! grep -aqF "aspetto la password di" $R/cifrato.log || { echo "FALLITO cifrato: password chiesta due volte"; fail=1; }
[ $fail = 0 ] && echo "OK    file recuperati dalla chiavetta: $(wc -l < $R/rovinato.txt) e $(wc -l < $R/cifrato.txt), uguali a quelli attesi"
exit $fail
