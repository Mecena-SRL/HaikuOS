#!/usr/bin/env bash
# Hub USB in QEMU: due hub in fila con tastiera, mouse, disco e scheda di rete; poi, a macchina accesa,
# la tastiera cambia porta, un hub intero si stacca e si riattacca, e una tastiera arriva dietro un hub
# rimasto vuoto dall'avvio su un altro controller. L'hub di QEMU è USB 1.1: high speed, SuperSpeed e
# traduttore (TT) li provano i test del crate (`usb/tests/hub.rs`).
# Compila con le feature `usb-test,usbnet-test`: poi serve build.sh per tornare all'immagine normale.
set -uo pipefail
cd "$(dirname "$0")/.."
KERNEL_FEATURES=usbnet-test,usb-test bash scripts/build.sh >/dev/null 2>&1 || { echo "FALLITO build"; exit 1; }
L=build/usb-hub.log
rm -f $L build/uh-qmp.sock
python3 -c 'd = bytearray(1 << 20); d[3:11] = b"HAIKUUSB"; d[510:512] = b"\x55\xAA"; open("build/uh-disk.img", "wb").write(d)'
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
vm=""
trap 'kill $web $vm 2>/dev/null' EXIT
timeout 200 qemu-system-x86_64 -smp 2 -m 512M -display none -device VGA,vgamem_mb=16 -no-reboot -snapshot \
  -drive file=build/haikuos.img,format=raw,if=ide,index=0,media=disk -serial file:$L \
  -device qemu-xhci,id=x,p2=4,p3=4 -device qemu-xhci,id=y,p2=4,p3=4 \
  -device usb-hub,bus=x.0,port=1,id=h1 -device usb-hub,bus=x.0,port=1.3,id=h2 -device usb-hub,bus=y.0,port=2,id=h3 \
  -device usb-mouse,bus=x.0,port=1.1 -device usb-kbd,bus=x.0,port=1.3.2,id=k \
  -drive file=build/uh-disk.img,format=raw,if=none,id=d -device usb-storage,bus=x.0,port=1.3.4,drive=d \
  -netdev user,id=n0 -device usb-net,netdev=n0,bus=x.0,port=1.3.8,id=n \
  -qmp unix:build/uh-qmp.sock,server,nowait >/dev/null 2>build/usb-hub-qemu.log &
vm=$!
aspetta() { # $1 testo, $2 volte, $3 secondi
  local c; for _ in $(seq $(($3 * 5))); do c=$(grep -caE "$1" $L 2>/dev/null); [ "${c:-0}" -ge "$2" ] && return 0; sleep 0.2; done; return 1
}
fail=0
esito() { if [ "$1" = 0 ]; then echo "OK    $2"; else echo "FALLITO $2"; fail=1; fi; }
c() { grep -qaE "$1" $L; esito $? "$2"; }
qmp() { python3 - "$@" <<'EOF2'
import json, socket, sys
s = socket.socket(socket.AF_UNIX); s.connect("build/uh-qmp.sock"); f = s.makefile("rw"); f.readline()
def cmd(c):
    f.write(json.dumps(c) + "\n"); f.flush()
    while True:
        r = json.loads(f.readline())
        if "error" in r: print("qmp:", r["error"]["desc"])
        if "return" in r or "error" in r: return
cmd({"execute": "qmp_capabilities"})
w = sys.argv[1]
if w == "tasto": cmd({"execute": "send-key", "arguments": {"keys": [{"type": "qcode", "data": sys.argv[2]}]}})
if w == "via": cmd({"execute": "device_del", "arguments": {"id": sys.argv[2]}})
if w == "metti": cmd({"execute": "device_add", "arguments": dict(a.split("=") for a in sys.argv[2:])})
if w == "mouse": cmd({"execute": "input-send-event", "arguments": {"events": [{"type": "rel", "data": {"axis": "x", "value": 9}}]}})
EOF2
}
aspetta "prova usb-net .*byte" 1 120
c "hub USB alla porta [0-9]+: 8 porte" "hub sulla porta del controller"
c "hub USB alla porta [0-9]+\.3: 8 porte" "hub dietro un hub"
c "USB HID: 2 tra tastiere e mouse" "tastiera e mouse trovati all'avvio"
c "disco USB: settore 0 letto, firma 0x55AA presente, etichetta HAIKUUSB" "disco dietro due hub"
c "prova usb-net posto [0-9]: 2097152 byte giusti" "rete dietro due hub: 2 MB"
qmp tasto a; aspetta "tastiera: rapporto 00 00 04" 1 5; esito $? "tastiera dietro due hub"
qmp mouse; aspetta "mouse: rapporto" 1 5; esito $? "mouse dietro un hub"
qmp via k; aspetta "staccato un dispositivo" 1 5; esito $? "tastiera staccata dall'hub"
qmp metti driver=usb-kbd bus=x.0 port=1.5 id=k2; sleep 1.5
qmp tasto b; aspetta "tastiera: rapporto 00 00 05" 1 5; esito $? "tastiera su un'altra porta, a macchina accesa"
qmp via k2; aspetta "staccato un dispositivo" 2 5; esito $? "staccata di nuovo"
n=$(grep -ca "staccato un dispositivo" $L)
qmp via h1; aspetta "staccato un hub" 2 8; esito $? "hub staccato con quello che aveva sotto"
[ "$(grep -ca "staccato un dispositivo" $L)" = $((n + 3)) ]; esito $? "mouse, disco e rete staccati con l'hub"
qmp metti driver=usb-hub bus=x.0 port=1 id=h4; qmp metti driver=usb-net netdev=n0 bus=x.0 port=1.7 id=n2
n=$(grep -ca "prova usb-net .*2097152 byte giusti" $L)
aspetta "prova usb-net .*2097152 byte giusti" $((n + 1)) 25; esito $? "hub riattaccato: la rete riparte, 2 MB"
qmp metti driver=usb-kbd bus=y.0 port=2.4 id=k3; sleep 1.5
qmp tasto c; aspetta "tastiera: rapporto 00 00 06" 1 5; esito $? "tastiera dietro un hub vuoto dall'avvio"
kill $vm; wait $vm 2>/dev/null
grep -aE "hub USB|rete USB|prova usb|stacc|avviso|\[usb\] porta" $L; grep -v terminating build/usb-hub-qemu.log | head -5
if grep -qaE "PANIC|ECCEZIONE" $L; then echo "FALLITO eccezione"; fail=1; fi
exit $fail
