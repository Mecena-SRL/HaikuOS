#!/usr/bin/env bash
# Schede di rete USB in QEMU (docs/rete-driver-linux.md), tutte sullo stesso controller della tastiera:
# la usb-net di QEMU in RNDIS, un adattatore «RTL8156» finto (NCM, la configurazione buona è la seconda) e un
# telefono finto (NCM) che si attacca, si stacca e si riattacca a macchina accesa, un «RTL8153» finto (ECM) a cui si
# toglie e si rimette il cavo. Da ognuna 2 MB.
# Compila con la feature `usbnet-test`: poi serve build.sh per tornare all'immagine normale.
set -uo pipefail
cd "$(dirname "$0")/.."
KERNEL_FEATURES=usbnet-test,usb-test bash scripts/build.sh >/dev/null 2>&1 || { echo "FALLITO build"; exit 1; }
L=build/usb-rete.log; T=build/usb-telefono.log; R=build/usb-realtek.log; E=build/usb-rtl8153.log
rm -f $L $T $R $E build/ur-*.sock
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
python3 scripts/usb-rete-finta.py build/ur-t.sock telefono 7101 7102 --staccata >$T 2>&1 & tel=$!
python3 scripts/usb-rete-finta.py build/ur-r.sock realtek 7201 7202 >$R 2>&1 & rtl=$!
python3 scripts/usb-rete-finta.py build/ur-e.sock rtl8153 7301 7302 >$E 2>&1 & ecm=$!
vm=""
trap 'kill $web $tel $rtl $ecm $vm 2>/dev/null' EXIT
for _ in $(seq 50); do [ -S build/ur-t.sock ] && [ -S build/ur-r.sock ] && [ -S build/ur-e.sock ] && break; sleep 0.1; done
rete() { echo "-netdev user,id=u$1 -netdev hubport,id=a$1,hubid=$1,netdev=u$1 -netdev socket,id=s$1,udp=127.0.0.1:$2,localaddr=127.0.0.1:$3 -netdev hubport,id=b$1,hubid=$1,netdev=s$1"; }
timeout 200 qemu-system-x86_64 -smp 2 -m 512M -display none -device VGA,vgamem_mb=16 -no-reboot -snapshot \
  -drive file=build/haikuos.img,format=raw,if=ide,index=0,media=disk -serial file:$L \
  -device qemu-xhci,id=x,p2=8,p3=8 -device usb-kbd,bus=x.0 \
  -netdev user,id=n0 -device usb-net,netdev=n0,bus=x.0 \
  $(rete 1 7101 7102) -chardev socket,id=ct,path=build/ur-t.sock -device usb-redir,chardev=ct,bus=x.0 \
  $(rete 2 7201 7202) -chardev socket,id=cr,path=build/ur-r.sock -device usb-redir,chardev=cr,bus=x.0 \
  $(rete 3 7301 7302) -chardev socket,id=ce,path=build/ur-e.sock -device usb-redir,chardev=ce,bus=x.0 \
  -qmp unix:build/ur-qmp.sock,server,nowait >/dev/null 2>build/usb-rete-qemu.log &
vm=$!
aspetta() { # $1 testo, $2 volte, $3 secondi
  local c; for _ in $(seq $(($3 * 5))); do c=$(grep -caE "$1" $L 2>/dev/null); [ "${c:-0}" -ge "$2" ] && return 0; sleep 0.2; done; return 1
}
fail=0
esito() { if [ "$1" = 0 ]; then echo "OK    $2"; else echo "FALLITO $2"; fail=1; fi; }
c() { grep -qaE "$1" "${3:-$L}"; esito $? "$2"; }
tasto() { python3 - "$1" <<'EOF2'
import json, socket, sys
s = socket.socket(socket.AF_UNIX); s.connect("build/ur-qmp.sock"); f = s.makefile("rw"); f.readline()
for c in [{"execute": "qmp_capabilities"}, {"execute": "send-key", "arguments": {"keys": [{"type": "qcode", "data": sys.argv[1]}]}}]:
    f.write(json.dumps(c) + "\n"); f.flush(); f.readline()
EOF2
}
OK2="2097152 byte giusti"
aspetta "prova usb-net .*byte" 1 120 && aspetta "prova usb-lan .*byte" 1 30
c "rete USB 0525:a4a2: RNDIS, usb-net" "RNDIS di QEMU riconosciuto"
c "prova usb-net posto [0-9]: $OK2" "RNDIS: 2 MB"
c "rete USB 0bda:8156: CDC-NCM, usb-lan" "adattatore Realtek: configurazione standard, conta come cavo"
c "configurazione 2" "Realtek: scelta la seconda configurazione" $R
c "prova usb-lan posto [0-9]: $OK2" "NCM SuperSpeed: 2 MB"
tasto a; aspetta "tastiera: rapporto 00 00 04" 1 5; esito $? "la tastiera sullo stesso controller funziona"
n=$(grep -caE "prova usb-net .*$OK2" $L)
kill -USR1 $tel
aspetta "prova usb-net .*$OK2" $((n + 1)) 25; esito $? "telefono attaccato a macchina accesa: 2 MB"
c "rete USB 18d1:4eec: CDC-NCM, usb-net" "telefono riconosciuto"
kill -USR1 $tel
aspetta "staccato un dispositivo" 1 10; esito $? "telefono staccato"
sleep 1; kill -USR1 $tel
aspetta "prova usb-net .*$OK2" $((n + 2)) 25; esito $? "telefono riattaccato: 2 MB"
[ "$(grep -aoE "prova usb-net posto [0-9]" $L | tail -2 | sort -u | wc -l)" = 1 ]; esito $? "riattaccato: stesso posto nel registro"
tasto b; aspetta "tastiera: rapporto 00 00 05" 1 5; esito $? "la tastiera funziona ancora"
c "rete USB 0bda:8153: CDC-ECM, usb-lan" "RTL8153: configurazione standard, conta come cavo"
[ "$(grep -aoE "prova usb-lan posto [0-9]: $OK2" $L | sort -u | wc -l)" = 2 ]; esito $? "ECM: 2 MB"
s=$(grep -ca "usb-lan: cavo staccato" $L); k=$(grep -ca "usb-lan: cavo collegato" $L)
kill -USR2 $ecm; aspetta "usb-lan: cavo staccato" $((s + 1)) 3; esito $? "cavo staccato: lo si sa subito"
sleep 4; kill -USR2 $ecm
aspetta "usb-lan: cavo collegato" $((k + 1)) 3; esito $? "cavo riattaccato"
aspetta "prova usb-lan .*$OK2" 3 20; esito $? "cavo riattaccato: indirizzo nuovo e 2 MB"
kill $vm; wait $vm 2>/dev/null; sleep 0.5
grep -aE "rete USB|prova usb|cavo |rete unica|\[usb\] stacc" $L; tail -n 1 $T $R $E; cat build/usb-rete-qemu.log | grep -v "terminating" | head -5
if grep -qaE "PANIC|ECCEZIONE" $L; then echo "FALLITO eccezione"; fail=1; fi
if grep -qE "SBAGLIATO|Traceback" $T $R $E; then echo "FALLITO blocco NCM"; fail=1; fi
exit $fail
