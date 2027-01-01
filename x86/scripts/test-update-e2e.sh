#!/usr/bin/env bash
# Aggiornamento completo in QEMU (docs/aggiornamenti.md): disco installato (build 1, slot A),
# server locale con slot.tar + manifest firmati col seme di prova; il kernel (update-test) scarica,
# verifica, scrive lo slot B e lo arma; al riavvio parte B (build 2) e il kernel lo conferma.
# Requisiti: quelli di test-update-slots.sh. Prima scripts/mkiso.sh.
set -uo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"
export MTOOLS_SKIP_CHECK=1
D=build/upde2e; rm -rf "$D"; mkdir -p "$D"
# Build 2 da pubblicare (kernel normale), poi build 1 di prova da installare.
HAIKU_BUILD=2 bash scripts/build.sh >/dev/null 2>&1 || { echo "FALLITO build 2"; exit 1; }
# GRUB accetta solo file firmati: stessa chiave di prova di mkiso.sh.
sig() { GNUPGHOME="$ROOT/build/gnupg" gpg -q --batch --yes -u "HaikuOS boot test" --detach-sign "$1"; }
mkdir -p "$D/esp/boot" && lz4 -l -q -f build/kernel.bin "$D/esp/boot/kernel.bin" && cp build/esp/boot/{loader.elf,kernel32.bin}{,.sig} "$D/esp/boot/" && sig "$D/esp/boot/kernel.bin"
tar --format=ustar -cf "$D/slot.tar" -C "$D/esp" boot
printf '07%.0s' $(seq 32) | HAIKU_TEST_SIGN=1 cargo run -q --release --manifest-path ../devtools/Cargo.toml --bin devtools -- sign 2 "$D/slot.tar" > "$D/manifest.txt" || { echo "FALLITO firma"; exit 1; }
HAIKU_UPDATE_BASE=http://10.0.2.2:8080 KERNEL_FEATURES=update-test bash scripts/build.sh >/dev/null 2>&1 || { echo "FALLITO build 1"; exit 1; }
lz4 -l -q -f build/kernel.bin build/esp/boot/kernel.bin && sig build/esp/boot/kernel.bin
python3 -m http.server 8080 --bind 127.0.0.1 --directory "$D" >/dev/null 2>&1 & srv=$!
sudo losetup -D
IMG=build/e2e.img; rm -f "$IMG"; truncate -s 1G "$IMG"
L=$(sudo losetup -fP --show "$IMG")
echo "$L" | sudo bash scripts/install-disk.sh "$L" --yes | tail -1
env() { sudo blockdev --flushbufs "${L}p1" "${L}p3"; sudo mtype -i "${L}p1" ::/boot/grub/grubenv | grep -a "^haiku_$1=" | cut -d= -f2; }
boot() { # secondi al più, registro, riga che si aspetta: poi si spegne
    rm -f "$2"
    cp /usr/share/OVMF/OVMF_VARS_4M.fd build/e2e-vars.fd
    # Macchina pc con disco IDE: in QEMU l'AHCI di q35 non parte (BAR5), il disco IDE di avvio sì.
    timeout "$1" qemu-system-x86_64 -machine pc -m 1G -display none -no-reboot \
        -drive if=pflash,format=raw,readonly=on,file=/usr/share/OVMF/OVMF_CODE_4M.fd \
        -drive if=pflash,format=raw,file=build/e2e-vars.fd -drive file="$IMG",format=raw,if=ide,index=0 \
        -netdev user,id=n0 -device e1000,netdev=n0 -serial file:"$2" >/dev/null 2>&1 &
    local vm=$!
    while kill -0 $vm 2>/dev/null && ! grep -qa "$3" "$2" 2>/dev/null; do sleep 1; done
    sleep 3; kill $vm 2>/dev/null; wait $vm 2>/dev/null
}
fail=0
ok() { if eval "$2"; then echo "OK    $1"; else echo "FALLITO $1"; fail=1; fi; }
boot 900 build/e2e-1.log "build 2 scritta e verificata\|installazione non riuscita"
ok "build 2 scaricata, verificata e scritta in B" 'grep -qa "build 2 scritta e verificata" build/e2e-1.log && [ "$(env try)" = b ]'
ok "slot B contiene la build 2" '[ "$(sudo mtype -i "${L}p3" ::/boot/build.txt)" = 2 ]'
mkdir -p "$D/b" && sudo mcopy -i "${L}p3" ::/boot/ucode.tar ::/boot/ucode.tar.sig "$D/b/"
ok "slot B tiene il microcodice che c'era, con la firma" 'cmp -s "$D/b/ucode.tar" build/esp/boot/ucode.tar && cmp -s "$D/b/ucode.tar.sig" build/esp/boot/ucode.tar.sig'
boot 300 build/e2e-2.log "build 2 confermata"
ok "al riavvio parte B e viene confermata" '[ "$(env boot)" = b ] && [ "$(env slot)" = b ] && grep -qa "build 2 confermata" build/e2e-2.log'
kill $srv 2>/dev/null; sudo losetup -d "$L"
rm -rf "$IMG" build/e2e-vars.fd "$D"
bash scripts/build.sh >/dev/null 2>&1 && lz4 -l -q -f build/kernel.bin build/esp/boot/kernel.bin && sig build/esp/boot/kernel.bin   # kernel normale di nuovo
exit $fail
