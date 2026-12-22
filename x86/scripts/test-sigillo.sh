#!/usr/bin/env bash
# Volume sigillato del sistema (docs/kintsugi.md) col kernel vero in QEMU: il disco installato ha la firma
# nello slot; dopo un avvio sano il kernel copia i file nel volume System e lo sigilla, all'avvio dopo ne
# controlla la firma. Un kernel con un'altra chiave non lo apre e non lo rifà.
# Ricompila il kernel con una chiave di prova; alla fine rimette quello normale.
set -uo pipefail
cd "$(dirname "$0")/.."
D=build/sigillo; rm -rf "$D"; mkdir -p "$D/slot/boot"
hdev() { cargo run -q --release --manifest-path ../devtools/Cargo.toml --bin devtools -- "$@" 2>/dev/null; }
SEED=$(printf 'prova del sigillo' | sha256sum | cut -c1-64)
PUB=$(echo "$SEED" | hdev pubkey); ALTRA=$(printf 'altra' | sha256sum | cut -c1-64 | hdev pubkey)
HAIKU_RELEASE_PUBKEY=$PUB bash scripts/build.sh >"$D/build.log" 2>&1 || { echo "FALLITO build"; exit 1; }
cp build/haikuos.img "$D/avvio.img"
cp build/kernel.bin "$D/slot/boot/"
tar --format=ustar --owner=0 --group=0 --numeric-owner --sort=name --mtime=@0 -cf "$D/slot/boot/nvfw.tar" -C ../firmware --exclude='*.md' ath9k_htc
echo "$SEED" | bash scripts/mkseal.sh 1 "$D/slot" 2>/dev/null || { echo "FALLITO firma"; exit 1; }
(cd ../apps/disks && cargo run -q --release --example installato -- ../../x86/$D/disco.img ../../x86/$D/slot) 2>/dev/null || { echo "FALLITO immagine"; exit 1; }
# Lo stesso kernel con un'altra chiave pubblica (stessa lunghezza, sul posto).
python3 - "$D/avvio.img" "$D/altra.img" "$PUB" "$ALTRA" <<'P'
import sys
a, b, pub, altra = sys.argv[1:]
d = open(a, "rb").read(); assert d.count(pub.encode()) == 1
open(b, "wb").write(d.replace(pub.encode(), altra.encode()))
P
[ $? = 0 ] || { echo "FALLITO chiave"; exit 1; }
ELENCO="[ok] /System in File: $((1 + $(tar -tf "$D/slot/boot/nvfw.tar" | grep -vc '/$'))) file firmati"
fail=0
ok() { if grep -aqF "$2" "$D/$1"; then echo "OK    $2"; else echo "FALLITO $2"; fail=1; fi; }
no() { if grep -aqF "$2" "$D/$1"; then echo "FALLITO presente: $2"; fail=1; else echo "OK    assente: $2"; fi; }
boot() { # immagine di avvio, registro, riga da aspettare
    rm -f "$D/$2"
    timeout 240 qemu-system-x86_64 -snapshot -drive file="$D/$1",format=raw,if=ide,index=0,media=disk -device ahci,id=ahci0 \
        -drive file="$D/disco.img",format=raw,if=none,id=s0,snapshot=off -device ide-hd,drive=s0,bus=ahci0.0,rotation_rate=7200 \
        -m 768M -display none -no-reboot -serial file:"$D/$2" >/dev/null 2>&1 &
    local pid=$!
    for _ in $(seq 400); do grep -aqF -e "$3" -e "[PANIC]" "$D/$2" 2>/dev/null && break; kill -0 $pid 2>/dev/null || break; sleep 0.5; done
    sleep 1; kill $pid 2>/dev/null; wait $pid 2>/dev/null
}
echo "--- avvio 1: dallo slot al volume sigillato ---"
boot avvio.img 1.log "$ELENCO"
ok 1.log "[ok] Kintsugi: sistema sigillato con la build 1"
ok 1.log "$ELENCO"
# Il disco è rigido (rotation_rate): a sistema fermo parte anche la deframmentazione (`kintsugi/src/defrag.rs`).
ok 1.log "[ok] Kintsugi: file in ordine sul disco rigido"
echo "--- avvio 2: la firma è valida ---"
boot avvio.img 2.log "$ELENCO"
ok 2.log "[ok] Kintsugi: sistema sigillato, build 1, firma valida"
ok 2.log "$ELENCO"
echo "--- avvio 3: un kernel con un'altra chiave non si fida ---"
boot altra.img 3.log "sistema non sigillato"
ok 3.log "[errore] Kintsugi: il sigillo del sistema non torna (BadSeal): il volume resta chiuso"
ok 3.log "[errore] Kintsugi: sistema non sigillato (BadSeal)"
ok 3.log "[ok] /System in File: 0 file firmati"
echo "--- avvio 4: il volume buono è rimasto ---"
boot avvio.img 4.log "$ELENCO"
ok 4.log "[ok] Kintsugi: sistema sigillato, build 1, firma valida"
for n in 1 2 3 4; do no $n.log "[PANIC]"; done
bash scripts/build.sh >/dev/null 2>&1   # kernel normale di nuovo
exit $fail
