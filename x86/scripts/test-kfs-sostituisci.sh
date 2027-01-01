#!/usr/bin/env bash
# Sostituzione di un disco guasto dall'app Dischi (docs/kintsugi.md), col kernel vero in QEMU:
# un pool a specchio parte con un disco solo, dalla scrivania il disco nuovo prende il posto di
# quello che manca, poi il sistema riparte col solo disco nuovo. Poi un disco muore a sistema
# acceso: il pool va avanti, avvisa, e si sostituisce senza riavviare; con un disco di scorta non serve fare
# niente, e un disco che manca si può togliere senza metterne uno nuovo; un
# volume cambia protezione in sottofondo, anche se a metà ci si spegne. Richiede build/haikuos.img.
# HAIKU_CPU=max prova le vie veloci con AVX2 (la CPU predefinita di QEMU non lo ha).
# Schermate: build/sost-*.png (servono Pillow per il PNG).
set -uo pipefail
cd "$(dirname "$0")/.."
immagini() {
  (cd ../apps/disks && cargo run -q --release --example specchio -- ../../x86/build "$@") 2>/dev/null || { echo "FALLITO immagini"; exit 1; }
}
immagini
fail=0
check() { if grep -aqF "$2" "$1"; then echo "OK    $2"; else echo "FALLITO $2"; fail=1; fi; }
absent() { if grep -aqF "$2" "$1"; then echo "FALLITO presente: $2"; fail=1; else echo "OK    assente: $2"; fi; }
sock=build/sost.sock
# I metadati si controllano in sottofondo dopo l'avvio.
controllati() { for _ in $(seq 30); do grep -aqF "metadati controllati" "$1" && return; sleep 0.5; done; }
boot() { # $1 = registro, poi i dischi
  local log=$1; shift
  rm -f "$log" $sock
  timeout 300 qemu-system-x86_64 -cpu "${HAIKU_CPU:-qemu64}" -snapshot -drive file=build/sost-ide.img,format=raw,if=ide,index=0,media=disk \
    -device ahci,id=ahci0 "$@" -m 512M -display none -no-reboot -serial file:"$log" \
    -qmp unix:$sock,server,nowait -vga none -device virtio-gpu-pci,id=vgpu,xres=1280,yres=800 >build/sost-qemu.txt 2>&1 &
  pid=$!
  for _ in $(seq 1 240); do grep -qF -e "[desk] scrivania pronta" -e "[PANIC]" "$log" 2>/dev/null && break; sleep 0.5; done
}
# Passi sulla scrivania: click=x,y, shot=nome, key=tasto, hmp=comando del monitor, usr1=pid, sleep=secondi.
passi() {
python3 - $sock "$@" <<'P'
import json, os, signal, socket, sys, time
s = socket.socket(socket.AF_UNIX); s.connect(sys.argv[1]); f = s.makefile("rw"); f.readline()
def cmd(c, a=None):
    f.write(json.dumps({"execute": c, **({"arguments": a} if a else {})}) + "\n"); f.flush()
    while "return" not in (r := json.loads(f.readline())) and "error" not in r: pass
def key(k): cmd("send-key", {"keys": [{"type": "qcode", "data": k}]}); time.sleep(0.4)
pos = [640, 400]
def click(x, y):
    dx, dy = x - pos[0], y - pos[1]; pos[:] = [x, y]
    while dx or dy:
        sx, sy = max(-20, min(20, dx)), max(-20, min(20, dy))
        cmd("input-send-event", {"events": [{"type": "rel", "data": {"axis": a, "value": v}} for a, v in (("x", sx), ("y", sy)) if v]})
        time.sleep(0.05); dx -= sx; dy -= sy
    time.sleep(0.4)
    for down in (True, False):
        cmd("input-send-event", {"events": [{"type": "btn", "data": {"button": "left", "down": down}}]}); time.sleep(0.3)
    time.sleep(1)
def shot(n):
    cmd("screendump", {"filename": f"build/sost-{n}.ppm", "device": "vgpu"}); time.sleep(0.5)
    try:
        from PIL import Image; Image.open(f"build/sost-{n}.ppm").save(f"build/sost-{n}.png")
    except ImportError: pass
cmd("qmp_capabilities")
key("ret"); time.sleep(3); key("meta_l")
for c in "dischi": key(c)
time.sleep(1); key("ret"); time.sleep(2)
for a in sys.argv[2:]:
    k, _, v = a.partition("=")
    if k == "click": click(*map(int, v.split(",")))
    elif k == "shot": shot(v)
    elif k == "key": key(v)
    elif k == "sleep": time.sleep(float(v))
    elif k == "hmp": cmd("human-monitor-command", {"command-line": v})
    elif k == "usr1": os.kill(int(v), signal.SIGUSR1)
P
}
cp build/haikuos.img build/sost-ide.img # copia: può girare insieme a test-qemu.sh
nuovo=(-drive file=build/spec-nuovo.img,format=raw,if=none,id=s0,snapshot=off -device ide-hd,drive=s0,bus=ahci0.0)
tre=(-drive file=build/spec-a.img,format=raw,if=ide,index=1,media=disk,snapshot=off
  -drive file=build/spec-b.img,format=raw,if=none,id=s1,snapshot=off,werror=report,rerror=report -device ide-hd,drive=s1,bus=ahci0.0
  -drive file=build/spec-nuovo.img,format=raw,if=none,id=s2,snapshot=off -device ide-hd,drive=s2,bus=ahci0.1)
echo "--- avvio 1: manca il disco 1, si sostituisce ---"
boot build/sost1.log -drive file=build/spec-b.img,format=raw,if=ide,index=1,media=disk,snapshot=off "${nuovo[@]}"
# Pool Kintsugi (il disco che manca è già scelto), «Sostituisci il disco», «Sostituisci».
passi click=285,325 shot=1 click=588,197 shot=2 click=738,441 sleep=3 shot=3
kill $pid 2>/dev/null; wait $pid 2>/dev/null
check build/sost1.log "[avviso] Kintsugi: manca il disco 1 del pool"
check build/sost1.log "Kintsugi: pool di sistema su ide1p1 (60 MB) montato"
check build/sost1.log "[ok] Kintsugi: disco 1 del pool sostituito con ahci0"
absent build/sost1.log "[PANIC]"
echo "--- avvio 2: solo il disco nuovo ---"
boot build/sost2.log "${nuovo[@]}"
controllati build/sost2.log
kill $pid 2>/dev/null; wait $pid 2>/dev/null
check build/sost2.log "Kintsugi: pool di sistema su ahci0p1 (90 MB) montato, avvio n. 2"
check build/sost2.log "[avviso] Kintsugi: manca il disco 2 del pool"
check build/sost2.log "riparati, 0 persi"
absent build/sost2.log "[PANIC]"
echo "--- avvio 3: un disco si rompe a sistema acceso ---"
immagini
boot build/sost3.log "${tre[@]}"
# Pool, il SATA muore, «Verifica» (in sottofondo); la finestra si aggiorna da sola; poi si sostituisce.
passi click=285,373 "hmp=drive_del s1" click=905,197 sleep=1 shot=4 sleep=6 shot=5 click=588,197 click=738,441 sleep=1 shot=6 sleep=5
kill $pid 2>/dev/null; wait $pid 2>/dev/null
check build/sost3.log "pool di sistema su ide1p1, ahci0p1 (2 dispositivi)"
check build/sost3.log "[errore] Kintsugi: il disco 2 del pool (QEMU HARDDISK · ahci0p1) non risponde più"
check build/sost3.log " 0 riparati, 0 persi"
check build/sost3.log "[ok] Kintsugi: disco 2 del pool sostituito con ahci1"
check build/sost3.log "[ok] Kintsugi: disco 2 del pool ricostruito"
absent build/sost3.log "[PANIC]"
echo "--- avvio 4: solo il disco nuovo ---"
boot build/sost4.log "${nuovo[@]}"
controllati build/sost4.log
kill $pid 2>/dev/null; wait $pid 2>/dev/null
check build/sost4.log "Kintsugi: pool di sistema su ahci0p1 (90 MB) montato, avvio n. 2"
check build/sost4.log "riparati, 0 persi"
echo "--- avvio 5: disco di scorta ---"
immagini
boot build/sost5.log "${tre[@]}"
# Pool, «Aggiungi un disco», «Uso: di scorta», «Aggiungi»; poi un disco muore e non si tocca niente.
passi click=285,373 click=588,197 shot=7 click=700,381 shot=8 click=738,480 sleep=1 shot=9 sleep=4 "hmp=drive_del s1" click=905,197 sleep=1 shot=10 sleep=6 shot=11
kill $pid 2>/dev/null; wait $pid 2>/dev/null
check build/sost5.log "[ok] Kintsugi: disco di scorta: ahci1"
check build/sost5.log "è entrata al posto del disco 2 del pool: si ricostruisce"
check build/sost5.log "[ok] Kintsugi: disco 2 del pool ricostruito"
absent build/sost5.log "[PANIC]"
echo "--- avvio 6: solo la ex scorta ---"
boot build/sost6.log "${nuovo[@]}"
# Manca l'altro disco e non c'è niente da mettere: «Togli dal pool», e il pool va avanti con uno.
passi click=285,277 shot=12 click=738,197 shot=13 key=ret sleep=2 shot=14
kill $pid 2>/dev/null; wait $pid 2>/dev/null
check build/sost6.log "Kintsugi: pool di sistema su ahci0p1 (90 MB) montato, avvio n. 2"
check build/sost6.log "[ok] Kintsugi: disco 1 tolto dal pool"
check build/sost6.log "riparati, 0 persi"
echo "--- avvio 7: nessun disco manca più ---"
boot build/sost7.log "${nuovo[@]}"
controllati build/sost7.log
kill $pid 2>/dev/null; wait $pid 2>/dev/null
check build/sost7.log "Kintsugi: pool di sistema su ahci0p1 (90 MB) montato, avvio n. 3"
absent build/sost7.log "manca il disco"
check build/sost7.log "riparati, 0 persi"
echo "--- avvio 8: un disco sano esce dal pool in sottofondo ---"
immagini
boot build/sost8.log "${tre[@]}"
passi click=285,373 click=738,197 key=ret shot=15 sleep=5 shot=16
kill $pid 2>/dev/null; wait $pid 2>/dev/null
check build/sost8.log "[ok] Kintsugi: il disco 1 esce dal pool: sposto i dati in sottofondo"
check build/sost8.log "[ok] Kintsugi: disco 1 tolto dal pool, 5"
absent build/sost8.log "[PANIC]"
echo "--- avvio 9: solo il disco rimasto ---"
boot build/sost9.log -drive file=build/spec-b.img,format=raw,if=none,id=s1,snapshot=off -device ide-hd,drive=s1,bus=ahci0.0
controllati build/sost9.log
kill $pid 2>/dev/null; wait $pid 2>/dev/null
check build/sost9.log "Kintsugi: pool di sistema su ahci0p1 (60 MB) montato, avvio n. 2"
absent build/sost9.log "manca il disco"
check build/sost9.log "riparati, 0 persi"
echo "--- avvio 10: un volume cambia protezione, e si spegne a metà ---"
immagini
boot build/sost10.log "${tre[@]}"
# Pool, un disco reso lento per fermarsi a metà, «Protezione», «Parità 1», «Cambia».
passi click=285,373 "hmp=block_set_io_throttle s1 150000 0 0 0 0 0" click=832,197 click=700,358 click=700,358 shot=17 click=738,455 sleep=2 shot=18
kill $pid 2>/dev/null; wait $pid 2>/dev/null
check build/sost10.log "[ok] Kintsugi: volume Sistema: cambio protezione in sottofondo (Parità 1)"
absent build/sost10.log "protezione cambiata"
absent build/sost10.log "[PANIC]"
echo "--- avvio 11: il cambio riprende da solo ---"
boot build/sost11.log "${tre[@]}"
passi click=285,373 sleep=3 shot=19
kill $pid 2>/dev/null; wait $pid 2>/dev/null
check build/sost11.log "[ok] Kintsugi: un volume stava cambiando protezione: riprendo in sottofondo"
check build/sost11.log "[ok] Kintsugi: volume Sistema: protezione cambiata (Parità 1)"
absent build/sost11.log "blocchi persi"
echo "--- avvio 12: regge un disco rotto ---"
boot build/sost12.log -drive file=build/spec-b.img,format=raw,if=none,id=s1,snapshot=off -device ide-hd,drive=s1,bus=ahci0.0
controllati build/sost12.log
kill $pid 2>/dev/null; wait $pid 2>/dev/null
check build/sost12.log "Kintsugi: pool di sistema su ahci0p1 (60 MB) montato, avvio n. 3"
check build/sost12.log "riparati, 0 persi"
absent build/sost12.log "[PANIC]"
echo "--- avvio 13: un disco che non scrive più ma si legge ancora, senza copie altrove ---"
immagini 1
printf '[inject-error]\nevent = "none"\niotype = "write"\nerrno = "5"\n[inject-error]\nevent = "none"\niotype = "flush"\nerrno = "5"\n' > build/guasto.conf
boot build/sost13.log "${tre[@]/build\/spec-b.img/blkdebug:build/guasto.conf:build/spec-b.img}"
passi click=285,373 shot=20 click=588,197 click=738,441 sleep=1 shot=21 sleep=5 shot=22
kill $pid 2>/dev/null; wait $pid 2>/dev/null
check build/sost13.log "[ok] Kintsugi: disco 2 del pool sostituito con ahci1"
check build/sost13.log " 0 persi"
check build/sost13.log "recuperati dal disco vecchio"
absent build/sost13.log "[PANIC]"
echo "--- avvio 14: senza il disco vecchio non manca niente ---"
boot build/sost14.log "${tre[@]:0:2}" "${tre[@]:6}"
# Poi in fondo alla pagina: «Limite e spazio garantito» del volume Sistema, una taglia, «Cambia»; e
# «Ignora le maiuscole», «Ignora» (il clic a vuoto chiude la barra dell'esito, che sposta la pagina).
passi click=285,325 click=905,197 sleep=5 shot=23 key=end shot=24 click=490,547 shot=25 key=right key=ret sleep=1 shot=26 \
  click=900,547 sleep=1 shot=27 click=655,566 shot=28 key=ret sleep=2 shot=29
kill $pid 2>/dev/null; wait $pid 2>/dev/null
check build/sost14.log "(150 MB) montato, avvio n. 2"
check build/sost14.log " 0 riparati, 0 persi"
check build/sost14.log "[ok] Kintsugi: volume Sistema: limite 0 MB, garantiti 1 MB"
check build/sost14.log "[ok] Kintsugi: volume Sistema: i nomi ignorano le maiuscole"
absent build/sost14.log "[PANIC]"
absent build/sost14.log "manca il disco"
echo "--- avvio 15: un disco tace a sistema acceso, senza sparire ---"
# Sta su nbd-lento.py: dal segnale in poi ogni risposta arriva dopo 7 s, più di quanto aspetta il driver
# (QEMU, azzerando la porta, aspetta le richieste in volo: con ritardi lunghi si fermerebbe lui).
immagini
rm -f build/sost.nbd
python3 scripts/nbd-lento.py build/sost.nbd build/spec-b.img 7 0 & nbd=$!
for _ in $(seq 50); do [ -S build/sost.nbd ] && break; sleep 0.1; done
boot build/sost15.log -drive file=build/spec-a.img,format=raw,if=ide,index=1,media=disk,snapshot=off \
  -drive "file=nbd:unix:$PWD/build/sost.nbd,format=raw,if=none,id=s1,werror=report,rerror=report" -device ide-hd,drive=s1,bus=ahci0.0
passi click=285,325 usr1=$nbd click=905,197 sleep=1 shot=30
for _ in $(seq 120); do grep -aqF "non risponde più" build/sost15.log && break; sleep 0.5; done
sleep 6
kill -9 $nbd 2>/dev/null; kill $pid 2>/dev/null; wait $pid $nbd 2>/dev/null
check build/sost15.log "[errore] Kintsugi: il disco 2 del pool"
check build/sost15.log " 0 riparati, 0 persi"
absent build/sost15.log "[PANIC]"
echo "--- avvio 16: senza il disco muto c'è tutto ---"
boot build/sost16.log -drive file=build/spec-a.img,format=raw,if=ide,index=1,media=disk,snapshot=off
controllati build/sost16.log
kill $pid 2>/dev/null; wait $pid 2>/dev/null
check build/sost16.log "montato, avvio n. 2"
check build/sost16.log "[avviso] Kintsugi: manca il disco 2 del pool"
check build/sost16.log "riparati, 0 persi"
absent build/sost16.log "[PANIC]"
echo "--- avvio 17: un SSD come memoria veloce di dischi rotanti ---"
immagini 2 lenti
boot build/sost17.log "${tre[@]},rotation_rate=1"
# «Aggiungi un disco», «Uso» fino a «Memoria veloce», «Aggiungi»; poi l'SSD muore e non manca niente.
passi click=285,373 click=588,197 click=700,381 click=700,381 shot=31 key=ret sleep=3 shot=32 "hmp=drive_del s2" sleep=1 click=905,197 sleep=6 shot=33
kill $pid 2>/dev/null; wait $pid 2>/dev/null
check build/sost17.log "[ok] Kintsugi: memoria veloce: ahci1"
check build/sost17.log " 0 riparati, 0 persi"
absent build/sost17.log "non risponde più: si va avanti senza"
absent build/sost17.log "[PANIC]"
echo "--- avvio 18: torna da sola, e la si può togliere ---"
boot build/sost18.log "${tre[@]},rotation_rate=1"
passi click=285,373 key=down key=down click=700,373 shot=34 click=738,197 shot=35 key=ret sleep=2 shot=36
kill $pid 2>/dev/null; wait $pid 2>/dev/null
check build/sost18.log "[ok] Kintsugi: il disco 3 fa da memoria veloce"
absent build/sost18.log "manca il disco"
check build/sost18.log "[ok] Kintsugi: disco 3 tolto dal pool"
absent build/sost18.log "[PANIC]"
exit $fail
