#!/usr/bin/env bash
# Wi-Fi (AR9271) e Bluetooth USB finti in QEMU, sullo stesso controller di tastiera e hub: avvio insieme,
# scansione, reti aperta, WPA2 e WPA3 con 2 MB da ognuna (mentre le chiavi si rinnovano), caduta decisa dall'AP,
# stacco durante una scansione, riattacco: la rete torna da sola; poi un secondo avvio, che la ritrova. Intanto il
# Bluetooth trova e abbina una tastiera e un mouse LE, una tastiera e delle cuffie classiche, che tornano da soli dopo
# spento, stacco e riavvio; nelle cuffie suona un la. Vuole il pacchetto Python `cryptography`, e ffmpeg per riascoltarlo.
# Compila con le feature `radio-test,usb-test`: poi serve build.sh per tornare all'immagine normale.
set -uo pipefail
cd "$(dirname "$0")/.."
KERNEL_FEATURES=radio-test,usb-test bash scripts/build.sh >/dev/null 2>&1 || { echo "FALLITO build"; exit 1; }
L=build/usb-radio.log; W=build/usb-wifi.log; B=build/usb-bt.log
D=build/usb-radio-disk.img
rm -f $L $W $B $D build/uw-*.sock build/uw-chiavi.json build/uw-chiavi.json.sbc
truncate -s 64M $D
python3 - <<'EOF2' &
import http.server
B = (bytes(range(251)) * 8400)[:2 << 20]
class H(http.server.BaseHTTPRequestHandler):
    def do_GET(s):
        s.send_response(200); s.end_headers(); s.wfile.write(B)
    def log_message(*a): pass
http.server.ThreadingHTTPServer(("127.0.0.1", 8098), H).serve_forever()
EOF2
web=$!
vm=""; wifi=""; bt=""
trap 'kill $web $wifi $bt $vm 2>/dev/null' EXIT
accendi() { # registri di seriale, Wi-Fi e Bluetooth
rm -f build/uw-*.sock
python3 scripts/usb-radio-finta.py build/uw-w.sock wifi ../firmware/ath9k_htc/htc_9271-1.4.0.fw 7301 7302 >$2 2>&1 & wifi=$!
python3 scripts/usb-radio-finta.py build/uw-b.sock bt $1 build/uw-chiavi.json >$3 2>&1 & bt=$!
for _ in $(seq 50); do [ -S build/uw-w.sock ] && [ -S build/uw-b.sock ] && break; sleep 0.1; done
timeout 280 qemu-system-x86_64 -smp ${SMP:-2} -m 512M -display none -device VGA,vgamem_mb=16 -no-reboot -snapshot \
  -drive file=build/haikuos.img,format=raw,if=ide,index=0,media=disk -drive file=$D,format=raw,if=ide,index=1,media=disk,snapshot=off -serial file:$1 \
  -device qemu-xhci,id=x,p2=4,p3=4 -device usb-kbd,bus=x.0,port=1 -device usb-hub,bus=x.0,port=2 \
  -chardev socket,id=cw,path=build/uw-w.sock -device usb-redir,chardev=cw,bus=x.0,port=3 \
  -netdev user,id=u1 -netdev hubport,id=a1,hubid=1,netdev=u1 -netdev socket,id=s1,udp=127.0.0.1:7301,localaddr=127.0.0.1:7302 -netdev hubport,id=b1,hubid=1,netdev=s1 \
  -chardev socket,id=cb,path=build/uw-b.sock -device usb-redir,chardev=cb,bus=x.0,port=2.4 \
  -qmp unix:build/uw-qmp.sock,server,nowait >/dev/null 2>build/usb-radio-qemu.log &
vm=$!
}
accendi $L $W $B
aspetta() { # $1 testo, $2 volte, $3 secondi
  local c; for _ in $(seq $(($3 * 5))); do c=$(grep -caE "$1" $L 2>/dev/null); [ "${c:-0}" -ge "$2" ] && return 0; sleep 0.2; done; return 1
}
fail=0
esito() { if [ "$1" = 0 ]; then echo "OK    $2"; else echo "FALLITO $2"; fail=1; fi; }
c() { grep -qaE "$1" "${3:-$L}"; esito $? "$2"; }
tasto() { python3 - "$1" <<'EOF2'
import json, socket, sys
s = socket.socket(socket.AF_UNIX); s.connect("build/uw-qmp.sock"); f = s.makefile("rw"); f.readline()
for c in [{"execute": "qmp_capabilities"}, {"execute": "send-key", "arguments": {"keys": [{"type": "qcode", "data": sys.argv[1]}]}}]:
    f.write(json.dumps(c) + "\n"); f.flush(); f.readline()
EOF2
}
la() { # il suono arrivato alle cuffie: 440 Hz senza buchi
command -v ffmpeg >/dev/null || { echo "SALTATO suono nelle cuffie: manca ffmpeg"; return; }
ffmpeg -v error -f sbc -i build/uw-chiavi.json.sbc -ac 1 -f s16le - | python3 -c '
import array, sys
a = array.array("h", sys.stdin.buffer.read()); on = [i for i, x in enumerate(a) if abs(x) > 2000]
if not on: sys.exit("solo silenzio")
v = a[on[0] + 2000:on[-1] - 2000]; cross = [i for i in range(1, len(v)) if (v[i] < 0) != (v[i - 1] < 0)]
s = len(v) / 44100; hz = len(cross) / 2 / s; gap = max(b - a for a, b in zip(cross, cross[1:]))
print(f"cuffie: {s:.1f} s, {hz:.1f} Hz, distanza massima fra due zeri {gap} campioni (50 attesi)")
sys.exit(not (s > 2 and abs(hz - 440) < 3 and gap < 70))'
esito $? "Bluetooth: nelle cuffie si sente un la, senza buchi"
}
MB="2097152 byte giusti"
aspetta "prova wifi Studio:.*byte" 1 170
c "bluetooth: a0:02:03:04:05:06, HCI 12, produttore 10" "Bluetooth dietro un hub: acceso"
c "firmware intero, 51008 byte" "Wi-Fi: firmware caricato" $W
c "chip 140 rev 1, MAC 00:22:33:44:55:66" "Wi-Fi: chip ed EEPROM"
c "scansione dei canali 1-13, .* 3 reti" "Wi-Fi: scansione"
c "prova wifi: Officina canale 11" "Wi-Fi: reti per le Impostazioni"
c 'password sbagliata Some\("password sbagliata"\)' "Wi-Fi: password sbagliata riconosciuta"
c "prova wifi Casa: $MB" "Wi-Fi: rete aperta, 2 MB"
c "prova wifi Officina: $MB" "Wi-Fi: WPA2, 2 MB"
c "prova wifi Studio: $MB" "Wi-Fi: WPA3, 2 MB"
for r in Officina Studio; do c "$r chiavi rinnovate" "Wi-Fi: chiavi di $r cambiate durante i dati" $W; c "$r chiave di gruppo rinnovata" "Wi-Fi: chiave di gruppo di $r cambiata" $W; done
aspetta "dopo una scansione: $MB" 3 40; esito $? "Wi-Fi: dopo una scansione i dati riprendono"
kill -USR2 $wifi
aspetta "dopo una caduta: $MB" 1 40; esito $? "Wi-Fi: staccati dall'AP, di nuovo collegati da soli"
c "SA Query: siamo ancora noi" "Wi-Fi: un addio falso non stacca WPA3" $W
aspetta "nella rete unica Wifi sana true" 1 5; esito $? "Wi-Fi: nella rete unica"
sleep 1; kill -USR1 $wifi
aspetta "staccata durante una scansione" 1 15; esito $? "Wi-Fi staccato durante una scansione"
aspetta "staccato un dispositivo" 1 5; esito $? "Wi-Fi staccato"
tasto a; aspetta "tastiera: rapporto 00 00 04" 1 5; esito $? "la tastiera sullo stesso controller funziona"
kill -USR1 $wifi
aspetta "dopo lo stacco: $MB" 1 40; esito $? "Wi-Fi riattaccato: la rete torna da sola"
aspetta 'da spento Some\("il Wi-Fi è spento"\), collegata false, indirizzo false' 1 10; esito $? "Wi-Fi spento: niente rete né ricerche"
aspetta "riacceso: $MB" 1 30; esito $? "Wi-Fi riacceso: torna sulla rete di prima"
c "spento per 5 s, ritorni 0" "Wi-Fi spento: non ci riprova da solo"
c "Studio salutata" "Wi-Fi spento: saluta l'access point" $W
aspetta "scrivania ferma al più [0-9]{1,2} ms" 1 5; esito $? "la radio non ferma mai la scrivania per un decimo di secondo"
aspetta "wifi: rete salvata" 1 5; esito $? "Wi-Fi: rete ricordata sul disco"
c "prova trovati: Tastiera finta \(Tastiera\), Mouse finto \(Mouse\), Tastiera classica \(Tastiera\), Cuffie \(Cuffie o cassa\), Stampante \(Non ancora supportato\)" "Bluetooth: ricerca, LE e classici"
c "prova abbinato: Tastiera finta" "Bluetooth: tastiera abbinata scrivendo il numero"
c "prova abbinato: Mouse finto" "Bluetooth: mouse abbinato (modo vecchio)"
c "tastiera: rapporto \[00, 00, 05, 00\]" "Bluetooth: un tasto arriva"
c "prova abbinato: Tastiera classica" "Bluetooth classico: tastiera abbinata scrivendo il numero"
c "prova abbinato: Cuffie" "Bluetooth classico: cuffie abbinate"
c "tastiera: rapporto \[00, 00, 39, 00\]" "Bluetooth classico: un tasto arriva"
c "tasto del suono e9 true" "Bluetooth classico: tasti del suono"
c "audio Cuffie" "Bluetooth: le cuffie sono una scheda audio"
aspetta "tasto del suono b1 true" 1 20; esito $? "Bluetooth: pausa dalle cuffie"
c "luci a20102" "Bluetooth classico: si accende Bloc Maiusc" $B
aspetta "prova collegati" 1 20
c "Cuffie fermo dopo" "Bluetooth: finito il suono, le cuffie riposano" $B
la
c "mouse: rapporto \[00, 7f, fd, 00\]" "Bluetooth: il mouse si muove"
c "prova collegati: Tastiera finta Tastiera Some\(77\), Mouse finto Mouse Some\(55\), Tastiera classica Tastiera None, Cuffie Cuffie o cassa None" "Bluetooth: batterie"
aspetta "prova da spento: 0 collegati" 1 10; esito $? "Bluetooth spento: nessun collegamento"
c "zitta per [2-9]" "Bluetooth spento: la radio tace" $B
aspetta "prova riacceso" 1 15; esito $? "Bluetooth riacceso: tornano da soli"
c "bluetooth: dispositivi salvati" "Bluetooth: abbinati salvati"
kill -USR1 $bt; sleep 0.3
aspetta "staccato un dispositivo" 2 15; esito $? "Bluetooth staccato"
kill -USR1 $bt
aspetta "bluetooth: a0:02" 2 15; esito $? "Bluetooth riattaccato: acceso"
aspetta "prova dopo lo stacco: tornati" 1 15; esito $? "Bluetooth riattaccato: tornano da soli"
kill $vm $wifi $bt; wait $vm $wifi $bt 2>/dev/null
L2=build/usb-radio-2.log; rm -f $L2; accendi $L2 build/usb-wifi-2.log build/usb-bt-2.log
P=$L; L=$L2
aspetta "prova wifi dopo il riavvio: $MB" 1 90; esito $? "Wi-Fi: dopo il riavvio la rete torna da sola"
aspetta "prova dopo il riavvio: tornati" 1 30; esito $? "Bluetooth: dopo il riavvio tornano da soli"
kill $vm; wait $vm 2>/dev/null
grep -aE "wifi" $L2; if grep -qaE "PANIC|ECCEZIONE" $L2; then echo "FALLITO eccezione al secondo avvio"; fail=1; fi
L=$P
grep -aE "wifi|\[bt\]|bluetooth|\[usb\] (stacc|porta)|hub USB" $L; tail -n 40 $W; tail -n 12 $B; grep -v terminating build/usb-radio-qemu.log | head -5
if grep -qaE "PANIC|ECCEZIONE" $L; then echo "FALLITO eccezione"; fail=1; fi
if grep -qE "SBAGLIATO|Traceback" $W $B build/usb-*-2.log; then echo "FALLITO radio finta"; fail=1; fi
exit $fail
