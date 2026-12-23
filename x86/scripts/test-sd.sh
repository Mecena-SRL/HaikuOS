#!/usr/bin/env bash
# Lettore SD (SDHCI) in QEMU, con build/haikuos.img:
#   prova   scheda con l'area di prova: 8 MB scritti, riletti e confrontati all'avvio;
#   vuota   scheda di zeri come unico altro disco: il pool non ci nasce, resta di zeri;
#   chiusa  linguetta su «sola lettura»: si legge e non si scrive;
#   niente  lettore senza scheda: l'avvio non aspetta.
# L'emulatore ha solo schede SD con ADMA2 a 32 bit: eMMC, porta a mano ed errori sono nei test di `sdhci/`.
set -uo pipefail
cd "$(dirname "$0")/.."
T=$(mktemp -d build/sd.XXXX); trap 'rm -rf "$T"' EXIT
one() { # nome, opzioni della scheda
  local n=$1 log=build/sd-$1.log; shift; rm -f "$log"
  timeout 100 qemu-system-x86_64 -snapshot -drive file=build/haikuos.img,format=raw,if=ide,index=0,media=disk -m 512M \
    -display none -device VGA,vgamem_mb=64 -no-reboot -serial file:"$log" -device sdhci-pci "$@" >"$T/$n.err" 2>&1 &
  local pid=$!
  for _ in $(seq 1 900); do grep -qE "framebuffer VBE con desktop|^\[PANIC" "$log" 2>/dev/null && break; kill -0 $pid 2>/dev/null || break; sleep 0.1; done
  sleep 1; kill $pid 2>/dev/null; wait $pid 2>/dev/null
}
carta() { echo "-device sd-card,drive=c -drive file=$T/$1.img,format=raw,if=none,id=c"; }
truncate -s 64M "$T/prova.img" "$T/vuota.img"; cp "$T/vuota.img" "$T/chiusa.img"
python3 scripts/blk-area.py "$T/prova.img" 2048 >/dev/null
printf '\xEB\x3C\x90foto  ' | dd of="$T/chiusa.img" conv=notrunc status=none
# `-snapshot` vale per tutti i dischi: qui le scritture devono arrivare al file.
one prova $(carta prova),snapshot=off &
one vuota $(carta vuota),snapshot=off &
one chiusa $(carta chiusa),snapshot=off,readonly=on &
one niente &
wait
fail=0
c() { if grep -qaE "$2" build/sd-$1.log; then echo "OK    $1: $3"; else echo "FALLITO $1: $3"; fail=1; fi; }
no() { if grep -qaE "$2" build/sd-$1.log; then echo "FALLITO $1: $3"; fail=1; else echo "OK    $1: $3"; fi; }
for n in prova vuota chiusa niente; do c $n "framebuffer VBE con desktop" "avviato"; no $n "\[PANIC|\[ECCEZIONE" "nessun guasto"; done
c prova "^\[pci\] lettore SD 1b36:0007: storage-sdhci" "riconosciuto dalla mappa dei driver"
c prova "scheda SD: 4 fili a (25|50) MHz$" "scheda pronta a 4 fili"
c prova "\[blk\] sd0: .* 64 MB" "misura giusta"
c prova "\[blk\] sd0: area di prova 8192 KB .*verifica ok" "8 MB scritti e riletti uguali"

c vuota "scheda SD: 4 fili" "scheda vista"
if cmp -s <(head -c 64M /dev/zero) "$T/vuota.img"; then echo "OK    vuota: nessun byte scritto"; else echo "FALLITO vuota: scritta"; fail=1; fi
c chiusa "scheda SD: .*sola lettura" "linguetta vista"
c niente "lettore senza scheda" "posto vuoto"
exit $fail
