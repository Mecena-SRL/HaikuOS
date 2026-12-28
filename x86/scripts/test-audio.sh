#!/usr/bin/env bash
# Il suono nel kernel, in QEMU: Intel HDA, AC97, virtio, nessuna scheda, la cuffia USB di QEMU (USB Audio 1) e
# un'interfaccia da studio finta (USB Audio 2 col suo orologio, e MIDI: `usb-finta.py`), che si collega a
# scrivania aperta e poi si stacca; una webcam finta (`usb-webcam-finta.py`), che dà immagine e voce insieme. Quando arriva una scheda, ogni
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
  for _ in $(seq 1 400); do grep -qF -e "${fine:-[ok] core attivi}" -e "[PANIC]" "$log" 2>/dev/null && break; sleep 0.5; done
  kill $pid 2>/dev/null; wait $pid 2>/dev/null
}
one hda -device ich9-intel-hda -device hda-output,audiodev=snd0 -device hda-micro,audiodev=muta &
one ac97 -device AC97,audiodev=snd0 -device AC97,audiodev=muta &
wait # poche insieme: se l'emulatore resta indietro, la frequenza misurata è sbagliata
one virtio -device virtio-sound-pci,audiodev=snd0 -device virtio-sound-pci,audiodev=muta & # macchine virtuali
one niente -device ES1370,audiodev=muta & # senza driver: il motore non parte, il registro ne dice il nome
one usb -device qemu-xhci -device usb-audio,audiodev=snd0 &
# Chi calcola il suono da sé (Diapason) lo fa su un altro core, e il ciclo principale può anche fermarsi.
fine="calcolato da un altro core" one core -smp 2 -device ich9-intel-hda -device hda-output,audiodev=snd0 &
wait
# Un'app isolata suona da un altro core, dentro la quota del monolite, e registra solo col permesso del microfono.
# L'uscita è la cuffia USB (ha la precedenza sugli altoparlanti della scheda col microfono), dietro un hub.
fine="audio di un'app isolata" one app -smp 3 -device qemu-xhci,id=x -device usb-hub,bus=x.0,port=1 -device usb-audio,audiodev=snd0,bus=x.0,port=1.2 -device ich9-intel-hda -device hda-micro,audiodev=muta
# Chi suona dal vivo ha un core che fa solo i giri della scheda, quattro per millesimo. Quattro core: da solo.
fine="da un ingresso all'uscita" one vivo -smp 4 -device ich9-intel-hda -device hda-duplex,audiodev=muta
# Da sole: se l'emulatore resta indietro, il suo controller USB salta dei pacchetti.
finto() { # nome, programma che fa il dispositivo e le sue opzioni
  local nome=$1 prog=$2; shift 2
  rm -f build/finta.sock
  python3 scripts/$prog.py build/finta.sock "$@" >build/audio-$nome-usb.log 2>&1 &
  local pid=$!
  for _ in $(seq 50); do [ -S build/finta.sock ] && break; sleep 0.1; done
  one $nome -device qemu-xhci -chardev socket,id=f,path=build/finta.sock -device usb-redir,chardev=f ${con:-}
  wait $pid
}
fine="[usb] staccato" finto studio usb-finta build/audio-studio-usb.wav --attacca 25 --stacca 42
# La Fotocamera e il motore audio sullo stesso dispositivo: insieme, uno alla volta, staccato con tutti e due accesi, tornato.
# Un core solo: l'app isolata, che registra dalla webcam, lo divide con la scrivania.
con="-device ich9-intel-hda -device hda-output,audiodev=muta" fine="webcam 2, immagine e microfono" finto webcam usb-webcam-finta
cp build/audio-studio-usb.wav build/audio-studio.wav
bad=0
grep -a "calcolato da un altro core" build/audio-core.log | tr -d '\r'
grep -qa "\[ok\] audio calcolato da un altro core" build/audio-core.log || { echo "[ERRORE] il suono su un altro core"; bad=1; }
grep -a "dal vivo" build/audio-vivo.log | tr -d '\r'
[ "$(grep -ca "\[ok\] audio dal vivo.*giri sul core [1-9]" build/audio-vivo.log)" = 2 ] || { echo "[ERRORE] dal vivo"; bad=1; }
grep -a "app isolata" build/audio-app.log | tr -d '\r'
grep -qa "\[ok\] audio di un'app isolata: .*vuoto 0 volte, registrati [1-9]" build/audio-app.log && python3 - build/audio-app.wav <<'P' || { echo "[ERRORE] app isolata"; bad=1; }
import array, sys
b = open(sys.argv[1], "rb").read(); hz = int.from_bytes(b[24:28], "little")
x = array.array("h", b[44 : 44 + (len(b) - 44) // 4 * 4])[:: b[22]]
# Un secondo a 600 Hz per ognuno dei due giri dell'app, senza un buco di mezzo periodo dentro.
on = [i for i, v in enumerate(x) if abs(v) > 500]; cut = [0] + [k + 1 for k, (a, c) in enumerate(zip(on, on[1:])) if c - a > 60] + [len(on)]
note = [(on[a], on[c - 1]) for a, c in zip(cut, cut[1:]) if c - a > 100]
hz_di = lambda a, c: sum(1 for u, v in zip(x[a:c], x[a + 1 : c]) if u < 0 <= v) * hz / (c - a)
sue = [(a, c) for a, c in note if abs(hz_di(a, c) - 600) < 6]; n = sum(c - a for a, c in sue) / hz
print(f"nota di un'app isolata: {n:.3f} s in {len(sue)} pezzi")
sys.exit(not (1.98 < n < 2.02 and len(sue) <= 2))
P
grep -qa "\[ok\] audio MIDI" build/audio-studio.log && grep -qF "MIDI 09 90 48 01" build/audio-studio-usb.log || { echo "[ERRORE] MIDI"; bad=1; }
# La tastiera suona da sé il pianoforte: un La a 440 Hz, pochi millesimi dopo il tasto.
grep -qa "\[ok\] sintetizzatore: suono 0 pronto" build/audio-studio.log || { echo "[ERRORE] il pianoforte non è pronto"; bad=1; }
grep "dal tasto al suono" build/audio-studio-usb.log
python3 - build/audio-studio-usb.log build/audio-studio-usb.wav <<'P' || { echo "[ERRORE] tastiera MIDI"; bad=1; }
import array, re, sys, wave
n, ms = re.search(r"suono: (\d+) note, di solito ([\d.]+) ms", open(sys.argv[1]).read()).groups()
w = wave.open(sys.argv[2]); hz = w.getframerate(); x = array.array("h", w.readframes(w.getnframes()))
# L'ultima nota, dal suo punto più forte: il periodo dopo cui torna uguale a sé stessa.
t = max(range(len(x) - 2 * hz, len(x) - hz // 2), key=lambda i: abs(x[i])); s = x[t : t + 3000]
p = max(range(hz // 1000, hz // 200), key=lambda k: sum(s[i] * s[i + k] for i in range(0, 2500, 2)))
print(f"pianoforte: {hz / p:.0f} Hz")
sys.exit(not (int(n) >= 3 and float(ms) < 40 and abs(hz / p - 440) < 6))
P
grep -a "webcam [12]" build/audio-webcam.log | tr -d '\r'
[ "$(grep -ca "\[ok\] webcam [12]" build/audio-webcam.log)" = 8 ] && grep -qa "\[ok\] audio di un'app isolata: .*registrati [1-9]" build/audio-webcam.log && ! grep -a "\[ERRORE\]\|PANIC" build/audio-webcam.log || { echo "[ERRORE] webcam"; bad=1; }
grep -qaF "[usb] staccato" build/audio-studio.log || { echo "[ERRORE] staccata a macchina accesa"; bad=1; }
for n in hda ac97 virtio usb studio; do
  echo "== $n"; grep -a "audio" build/audio-$n.log | tr -d '\r'
  # La prima AC97 e la prima virtio hanno un ingresso che in QEMU non parte mai (file WAV): lì i due errori sono giusti.
  grep -a "\[ERRORE\] audio\|PANIC" build/audio-$n.log | grep -qv "porta 1: .*scheda ferma\|registrati 0 " && bad=1
  [ $n = usb ] || grep -qa "\[ok\] audio .*registrati" build/audio-$n.log || bad=1
  grep -qa "\[ok\] audio .*suonati" build/audio-$n.log || bad=1
  python3 - build/audio-$n.wav <<'P' || bad=1
import array, sys
b = open(sys.argv[1], "rb").read()
ch, hz = b[22], int.from_bytes(b[24:28], "little")
x = array.array("h", b[44 : 44 + (len(b) - 44) // 4 * 4])[::ch]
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
