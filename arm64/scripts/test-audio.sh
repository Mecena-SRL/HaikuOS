#!/usr/bin/env bash
# Il suono su QEMU virt ARM64 (scrivania con `audio-test`): una scheda che suona in un file e una che ascolta.
# Con `pci` le schede sono sul bus PCI, come nelle macchine virtuali dei Mac: due Intel HDA, una dietro un ponte.
# Ogni porta passa la prova dei driver e due secondi di nota; un altro core calcola un brano; chi suona dal vivo ha un
# core suo. Nel file la nota a 1 kHz dev'essere intera. SMP=1 per un core solo, PRONTO=1 per non ricompilare.
set -uo pipefail
cd "$(dirname "$0")/.."
[ -n "${PRONTO:-}" ] || cargo build --release --features desk,tablet,audio-test || exit 1
suona=virtio-sound-device ascolta=virtio-sound-device NOME="Audio virtuale" LOG=build-audio.log WAV=build-audio.wav
if [ "${1:-}" = pci ]; then
  suona="intel-hda,id=una,addr=3 -device hda-duplex,bus=una.0" ascolta="pcie-root-port,id=ponte,addr=4 -device intel-hda,id=due,bus=ponte -device hda-duplex,bus=due.0" NOME="HDA virtuale" LOG=build-audio-pci.log WAV=build-audio-pci.wav
fi
rm -f $LOG $WAV
# Agli indirizzi fissi QEMU dà i posti dall'ultimo: la scheda che suona nel file è la prima che il sistema trova.
timeout 170 qemu-system-aarch64 -M virt -cpu cortex-a72 -m 256M -smp "${SMP:-4}" -display none -serial "file:$LOG" \
  -kernel target/aarch64-unknown-none/release/haiku-arm64 -global virtio-mmio.force-legacy=false \
  -device ramfb -device virtio-tablet-device \
  -audiodev none,id=ascolta,timer-period=1000 -device $ascolta,audiodev=ascolta \
  -audiodev wav,id=suona,path=$WAV,timer-period=1000 -device $suona,audiodev=suona >/dev/null 2>&1 &
pid=$!
for _ in $(seq 800); do grep -qaE "\[ok\] Musica|PANIC|ECCEZIONE" $LOG 2>/dev/null && break; kill -0 $pid 2>/dev/null || break; sleep 0.2; done
kill $pid 2>/dev/null; wait $pid 2>/dev/null
grep -aE "audio|sintetizz|PANIC|ECCEZIONE|scrivania|Musica" $LOG
fail=0
c() { if grep -qaE "$1" $LOG; then echo "OK    $2"; else echo "FALLITO $2"; fail=1; fi; }
c "scrivania ARM64: avvio" "la scrivania parte"
c "\[ok\] audio $NOME porta 0" "la scheda passa la prova dei driver"
c "\[ok\] audio $NOME.*suonati" "due secondi di nota senza vuoti"
c "\[ok\] audio $NOME.*registrati" "due secondi di ascolto senza vuoti"
if [ "${SMP:-4}" -gt 2 ]; then
  c "\[ok\] audio calcolato da un altro core" "un brano calcolato da un altro core"
  [ "$(grep -caE "\[ok\] audio dal vivo.*giri sul core [1-9]" $LOG)" = 2 ]; esito=$?
  [ $esito = 0 ] && echo "OK    dal vivo con un core suo" || { echo "FALLITO dal vivo con un core suo"; fail=1; }
fi
# Il file non sa registrare: il suo microfono resta fermo. Senza un altro core nessuno calcola i brani.
if grep -aE "\[ERRORE\]|PANIC|ECCEZIONE" $LOG | grep -vE "porta 1: .*scheda ferma|registrati 0 |altro core \(None\)"; then echo "FALLITO altri errori"; fail=1; fi
c "\[ok\] Musica" "Musica apre un brano e lo suona"
# Le note nel file, a pezzi senza silenzi oltre mezzo periodo: la prova dei driver, poi il brano di Musica.
python3 - $WAV <<'P' || fail=1
import array, sys
b = open(sys.argv[1], "rb").read()
ch, hz = b[22], int.from_bytes(b[24:28], "little")
x = array.array("h", b[44 : 44 + (len(b) - 44) // 4 * 4])[::ch]
on = [i for i, v in enumerate(x) if abs(v) > 500] or sys.exit("FALLITO silenzio")
runs, start = [], on[0]
for a, c in zip(on, on[1:] + [on[-1] + 10**9]):
    if c - a > 40:
        s = x[start : a + 1]
        runs.append((len(s) / hz, sum(1 for p, q in zip(s, s[1:]) if p < 0 <= q) * hz / len(s)))
        start = c
fail = 0
for name, want in ("la nota di prova", 1.8), ("il brano di Musica", 8):
    ok = next((r for r in runs if r[0] > want and abs(r[1] - 1000) < 5), None)
    print(f"OK    {name} nel file senza buchi: {ok[0]:.2f} s, {ok[1]:.1f} Hz" if ok else f"FALLITO {name}: {[r for r in runs if r[0] > 0.1]}")
    runs, fail = runs[runs.index(ok) + 1 :] if ok else runs, fail or not ok
sys.exit(fail)
P
exit $fail
