#!/usr/bin/env bash
# Wi-Fi (AR9271) e Bluetooth USB finti in QEMU, sullo stesso controller di tastiera e hub: avvio insieme,
# scansione, reti aperta, WPA2 e WPA3 con 2 MB da ognuna (mentre le chiavi si rinnovano), caduta decisa dall'AP,
# stacco durante una scansione, riattacco: la rete torna da sola; poi un secondo avvio, che la ritrova. Intanto il
# Bluetooth trova e abbina una tastiera e un mouse LE, una tastiera classica e delle cuffie, che tornano da soli dopo spento, stacco e
# riavvio; è un Intel che vuole due programmi al primo avvio e un Realtek al secondo, che partono solo col loro firmware, e al terzo quello dei Mac (Broadcom), che non ne vuole; alle cuffie arriva una nota intera (al primo avvio in AAC, poi in SBC) anche se la scrivania è ferma, e
# dal loro microfono un'altra, a 16 kHz (pacchetti grandi con l'Intel, piccoli col Realtek) e a 8 kHz dopo lo stacco. Vuole il pacchetto Python `cryptography`.
# Compila con le feature `radio-test,usb-test`: poi serve build.sh per tornare all'immagine normale.
set -uo pipefail
cd "$(dirname "$0")/.."
KERNEL_FEATURES=radio-test,usb-test bash scripts/build.sh >/dev/null 2>&1 || { echo "FALLITO build"; exit 1; }
L=build/usb-radio.log; W=build/usb-wifi.log; B=build/usb-bt.log
D=build/usb-radio-disk.img
rm -f $L $W $B $D build/uw-*.sock build/uw-chiavi.json
truncate -s 64M $D
ascolta() { (cd ../haudio && cargo run -q --release --example cuffie -- "$@" 2>&1); }
ascolta microfono ../x86/build || { echo "FALLITO nota del microfono"; exit 1; }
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
accendi() { # registri di seriale, Wi-Fi e Bluetooth, marca del Bluetooth
rm -f build/uw-*.sock
python3 scripts/usb-radio-finta.py build/uw-w.sock wifi ../firmware/ath9k_htc/htc_9271-1.4.0.fw 7301 7302 >$2 2>&1 & wifi=$!
python3 scripts/usb-radio-finta.py build/uw-b.sock bt $1 build/uw-chiavi.json $4 >$3 2>&1 & bt=$!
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
accendi $L $W $B Lunar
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
MB="2097152 byte giusti"
aspetta "prova wifi Studio:.*byte" 1 170
c "firmware intero, 58024 byte" "Bluetooth: primo programma di un Intel in due tempi" $B
c "firmware intero, 812724 byte" "Bluetooth: secondo programma" $B
c "bluetooth: firmware ibt-0190-0041-usb.sfi" "Bluetooth: caricato"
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
c "prova trovati: Tastiera finta \(Tastiera\), Mouse finto \(Mouse\), Cuffie \(Cuffie o casse\), Tastiera classica \(Tastiera\), Stampante \(Non ancora supportato\)" "Bluetooth: ricerca, LE e classici"
c "prova abbinato: Tastiera finta" "Bluetooth: tastiera abbinata scrivendo il numero"
c "prova abbinato: Mouse finto" "Bluetooth: mouse abbinato (modo vecchio)"
c "tastiera: rapporto \[00, 00, 05, 00\]" "Bluetooth: un tasto arriva"
c "mouse: rapporto \[00, 7f, fd, 00\]" "Bluetooth: il mouse si muove"
c "prova collegati: Tastiera finta Tastiera Some\(77\), Mouse finto Mouse Some\(55\), Tastiera classica Tastiera None, Cuffie Cuffie o casse Some\(90\)" "Bluetooth: batterie"
c "prova abbinato: Tastiera classica" "Bluetooth classico: tastiera abbinata scrivendo il numero"
c "tastiera: rapporto \[00, 00, 39, 00\]" "Bluetooth classico: un tasto arriva"
c "tasto del suono e9 true" "Bluetooth classico: tasti del suono"
c "luci a20102" "Bluetooth classico: si accende Bloc Maiusc" $B
c "prova abbinato: Cuffie" "Cuffie: abbinate"
c "prova nota: ciclo fermo" "Cuffie: la nota parte"
c "ascolto finito: [0-9]+ pacchetti, buco più lungo [0-9]{1,2} ms, persi 0$" "Cuffie: nessun buco con la scrivania ferma" $B
c "volume 38" "Cuffie: il volume lo fanno loro" $B
c "\[bt\] tasto" "Cuffie: un loro tasto arriva"
intera() { # file, durata, che cosa, lunghezza della prima nota se ce n'è un'altra dietro
  local n; n=$(ascolta ../x86/build/$1 ${4:-}); echo "      $n"; [[ $n =~ "nota di "$2" ms, campioni storti 0"$ ]]; esito $? "$3"
}
c "bluetooth: musica in AAC" "Cuffie: scelto l'AAC"
intera usb-radio-musica-1.aac "1(29|30|31)[0-9]" "Cuffie: la nota arriva intera" 1300
M="prova microfono: voce dopo [0-9]{1,3} ms, più forte 1[5-7][0-9]{3}, campioni storti 0\s*$"
c "microfono a 16 kHz" "Microfono: voce a 16 kHz"
c "$M" "Microfono: la nota arriva intera, anche con la scrivania ferma"
c "voce finita: [0-9]+ byte, 0 pezzi fuori posto, buco più lungo [0-9]{1,2} ms, alternativa 6" "Microfono: anche a loro la voce arriva al suo passo" $B
intera usb-radio-voce-1.sbc "[23][0-9]{3}" "Microfono: intanto le cuffie suonano"
intera usb-radio-musica-2.aac "[1-4][0-9]{3}" "Microfono chiuso: torna la musica"
c "prova da spento: 0 collegati" "Bluetooth spento: nessun collegamento"
c "zitta per [2-9]" "Bluetooth spento: la radio tace" $B
c "prova riacceso" "Bluetooth riacceso: tornano da soli"
c "bluetooth: dispositivi salvati" "Bluetooth: abbinati salvati"
kill -USR1 $bt; sleep 0.3
aspetta "staccato un dispositivo" 2 15; esito $? "Bluetooth staccato"
kill -USR1 $bt
aspetta "bluetooth: a0:02" 2 15; esito $? "Bluetooth riattaccato: di nuovo il firmware, poi acceso"
aspetta "prova dopo lo stacco: tornati" 1 15; esito $? "Bluetooth riattaccato: tornano da soli"
aspetta "$M" 2 20; esito $? "Microfono a 8 kHz: la nota arriva intera"
c "microfono a 8 kHz" "Microfono: cuffie di una volta"
sleep 1; intera usb-radio-voce-2.pcm "[23][0-9]{3}" "Microfono a 8 kHz: intanto le cuffie suonano"
kill $vm $wifi $bt; wait $vm $wifi $bt 2>/dev/null
L2=build/usb-radio-2.log; rm -f $L2; accendi $L2 build/usb-wifi-2.log build/usb-bt-2.log Realtek
P=$L; L=$L2
aspetta "bluetooth: firmware rtl8761bu_fw.bin" 1 60; esito $? "Bluetooth: firmware di un Realtek"
aspetta "prova wifi dopo il riavvio: $MB" 1 90; esito $? "Wi-Fi: dopo il riavvio la rete torna da sola"
aspetta "prova dopo il riavvio: tornati" 1 30; esito $? "Bluetooth: dopo il riavvio tornano da soli"
aspetta "$M" 1 20; esito $? "Microfono coi pacchetti piccoli: la nota arriva intera"
sleep 1; intera usb-radio-2-voce-1.sbc "[23][0-9]{3}" "Microfono coi pacchetti piccoli: intanto le cuffie suonano"
c "bluetooth: musica in SBC" "Cuffie senza AAC: scelto SBC"
sleep 2; intera usb-radio-2-musica-1.sbc "[1-4][0-9]{3}" "Cuffie senza AAC: la musica torna intera"
kill $vm $wifi $bt; wait $vm $wifi $bt 2>/dev/null
L3=build/usb-radio-3.log; rm -f $L3; accendi $L3 build/usb-wifi-3.log build/usb-bt-3.log Apple
L=$L3
aspetta "bluetooth: a0:02:03:04:05:06, HCI 6, produttore 15" 1 60; esito $? "Bluetooth: quello di un Mac"
aspetta "prova dopo il riavvio: tornati" 1 60; esito $? "Bluetooth di un Mac: tastiere, mouse e cuffie tornano da soli"
aspetta "$M" 1 20; esito $? "Bluetooth di un Mac: il microfono delle cuffie"
kill $vm; wait $vm 2>/dev/null
for l in $L2 $L3; do grep -aE "wifi|bluetooth" $l; if grep -qaE "PANIC|ECCEZIONE" $l; then echo "FALLITO eccezione al riavvio ($l)"; fail=1; fi; done
L=$P
grep -aE "wifi|\[bt\]|bluetooth|\[usb\] (stacc|porta)|hub USB" $L; tail -n 40 $W; tail -n 12 $B; grep -v terminating build/usb-radio-qemu.log | head -5
if grep -qaE "PANIC|ECCEZIONE" $L; then echo "FALLITO eccezione"; fail=1; fi
if grep -qE "SBAGLIATO|Traceback" $W $B build/usb-*-[23].log; then echo "FALLITO radio finta"; fail=1; fi
exit $fail
