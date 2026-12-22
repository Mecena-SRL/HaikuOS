#!/usr/bin/env bash
# Il suono nel kernel, in QEMU: Intel HDA, AC97 e nessuna scheda, tre macchine insieme. All'avvio ogni
# porta passa la prova dei driver, poi due secondi di nota a 1 kHz che finisce in un file WAV: qui si
# controlla che sia intera, senza buchi. Richiede: KERNEL_FEATURES=audio-test scripts/build.sh
# È un emulatore: gli anticipi misurati dicono che il motore funziona, non la latenza di una scheda vera.
set -uo pipefail
cd "$(dirname "$0")/.."
# Il file WAV non sa registrare: a farlo è la seconda uscita di QEMU, `muta` (silenzio a tempo).
one() { # nome, dispositivi
  local log=build/audio-$1.log wav=build/audio-$1.wav; shift
  rm -f "$log" "$wav"
  timeout 240 qemu-system-x86_64 -snapshot -drive file=build/haikuos.img,format=raw,if=ide,index=0,media=disk \
    -m 512M -display none -no-reboot -serial file:"$log" -audiodev wav,id=snd0,path="$wav",timer-period=1000 -audiodev none,id=muta,timer-period=1000 "$@" >/dev/null 2>&1 &
  local pid=$!
  for _ in $(seq 1 400); do grep -qF -e "[ok] core attivi" -e "[PANIC]" "$log" 2>/dev/null && break; sleep 0.5; done
  kill $pid 2>/dev/null; wait $pid 2>/dev/null
}
one hda -device ich9-intel-hda -device hda-output,audiodev=snd0 -device hda-micro,audiodev=muta &
one ac97 -device AC97,audiodev=snd0 -device AC97,audiodev=muta &
one niente -device ES1370,audiodev=muta & # senza driver: il motore non parte, il registro ne dice il nome
wait
bad=0
for n in hda ac97; do
  echo "== $n"; grep -a "audio" build/audio-$n.log | tr -d '\r'
  # La prima AC97 ha un ingresso che in QEMU non parte mai (file WAV): lì i due errori sono giusti.
  grep -a "\[ERRORE\] audio\|PANIC" build/audio-$n.log | grep -qv "porta 1: .*scheda ferma\|registrati 0 " && bad=1
  grep -qa "\[ok\] audio .*registrati" build/audio-$n.log || bad=1
  python3 - build/audio-$n.wav <<'P' || bad=1
import array, sys
b = open(sys.argv[1], "rb").read()[44:]
x = array.array("h", b[: len(b) // 4 * 4])[::2]
hz = 44100 if len(sys.argv) < 3 else int(sys.argv[2])
on = [i for i, v in enumerate(x) if abs(v) > 500]
if not on: sys.exit("silenzio")
# La nota è il pezzo più lungo senza silenzi oltre mezzo periodo; i passaggi per lo zero danno i Hz.
best, start = (0, 0), on[0]
for a, c in zip(on, on[1:] + [on[-1] + 10**9]):
    if c - a > 40:
        best, start = max(best, (a - start, start)), c
n, at = best
seg = x[at : at + n]
up = sum(1 for a, c in zip(seg, seg[1:]) if a < 0 <= c)
jump = max(abs(a - c) for a, c in zip(seg[2000:-2000], seg[2001:-1999]))
print(f"nota intera {n / hz:.2f} s, {up * hz / n:.1f} Hz, salto massimo {jump}")
sys.exit(not (n > 1.8 * hz and abs(up * hz / n - 1000) < 5))
P
done
grep -qaF "[ok] core attivi" build/audio-niente.log || { echo "[ERRORE] senza scheda non parte"; bad=1; }
[ $bad = 0 ] && echo "[ok] audio in QEMU" || echo "[ERRORE] audio in QEMU"
exit $bad
