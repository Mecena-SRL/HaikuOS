#!/usr/bin/env bash
# Controller Bluetooth nati vuoti (docs/rete-driver-linux.md) in QEMU: un Realtek e un Intel finti che vogliono il
# programma del produttore, quello vero. Al primo avvio il sistema dice che serve e lo scarica da un server di qui, che
# la prima volta ne dà uno guasto; il controller parte e trova i dispositivi. Al secondo il file è già sul disco e il
# server non c'è. I programmi vengono da linux-firmware ($PROGRAMMI: cartella dove ci sono già).
# Compila con `radio-test`: poi serve build.sh per tornare all'immagine normale.
set -uo pipefail
cd "$(dirname "$0")/.."
export HAIKU_PROGRAMMI=http://10.0.2.2:8099/
KERNEL_FEATURES=radio-test bash scripts/build.sh >/dev/null 2>&1 || { echo "FALLITO build"; exit 1; }
F=${PROGRAMMI:-build/programmi}
C=$(grep -oE 'raw/[0-9a-f]{40}/' ../desk/src/bluetooth.rs)
for f in rtl_bt/rtl8761bu_fw.bin rtl_bt/rtl8761bu_config.bin intel/ibt-20-1-3.sfi intel/ibt-20-1-3.ddc; do
  [ -s $F/$f ] || curl -sSf --create-dirs -o $F/$f https://gitlab.com/kernel-firmware/linux-firmware/-/$C$f || { echo "SALTATO: $f non si scarica"; exit 0; }
done
fail=0; web=""; bt=""; vm=""
trap 'kill $web $bt $vm 2>/dev/null' EXIT
esito() { if [ "$1" = 0 ]; then echo "OK    $2"; else echo "FALLITO $2"; fail=1; fi; }
aspetta() { for _ in $(seq $(($3 * 5))); do grep -qaE "$1" $L 2>/dev/null && return 0; grep -qaE "PANIC|ECCEZIONE" $L 2>/dev/null && return 1; sleep 0.2; done; return 1; }
c() { aspetta "$1" 1 "${3:-20}"; esito $? "$chi: $2"; }
for chi in realtek intel; do
  D=build/bt-programma.img; K=build/bt-programma.json; rm -f $D $K $K.sbc; truncate -s 64M $D
  python3 - $F <<'P' &
import http.server, sys
visti = set()
class H(http.server.BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"
    def do_GET(s):
        d = open(sys.argv[1] + s.path, "rb").read(); a, b = map(int, s.headers["Range"].split("=")[1].split("-")); p = bytearray(d[a:b + 1])
        if (s.path, a) not in visti: p[0] ^= 1  # la prima volta è guasto
        visti.add((s.path, a))
        s.send_response(206); s.send_header("Content-Length", str(len(p))); s.end_headers(); s.wfile.write(p)
    def log_message(*a): pass
http.server.ThreadingHTTPServer(("127.0.0.1", 8099), H).serve_forever()
P
  web=$!
  for giro in 1 2; do
    L=build/bt-programma-$chi-$giro.log; R=build/bt-programma-radio-$chi-$giro.log; rm -f $L build/btp.sock
    python3 scripts/usb-radio-finta.py build/btp.sock bt $L $K $chi $F >$R 2>&1 & bt=$!
    for _ in $(seq 50); do [ -S build/btp.sock ] && break; sleep 0.1; done
    timeout 280 qemu-system-x86_64 -smp ${SMP:-2} -m 512M -display none -device VGA,vgamem_mb=16 -no-reboot -snapshot \
      -drive file=build/haikuos.img,format=raw,if=ide,index=0,media=disk -drive file=$D,format=raw,if=ide,index=1,media=disk,snapshot=off -serial file:$L \
      -netdev user,id=n0 -device virtio-net-pci,netdev=n0 -device qemu-xhci,id=x \
      -chardev socket,id=cb,path=build/btp.sock -device usb-redir,chardev=cb,bus=x.0 >/dev/null 2>&1 & vm=$!
    aspetta "scrivania pronta" 1 120
    if [ $giro = 1 ]; then
      c "prova programma: Per accenderlo serve quello di" "dice che cosa manca" 40
      c "prova programma: Non è arrivato" "un file guasto non entra" 60
      c "bluetooth: .*(rtl8761bu_config.bin|ibt-20-1-3.ddc) scaricato" "arrivano programma e regolazioni" 60
    fi
    c "bluetooth: programma .* caricato in" "programma caricato (avvio $giro)" 60
    c "bluetooth: a0:02:03:04:05:06" "acceso (avvio $giro)"
    if [ $giro = 1 ]; then
      c "prova abbinato: Cuffie" "trova e abbina i dispositivi" 60
      c "dispositivi salvati" "abbinati salvati"; sleep 3
    else
      ! grep -qa "prova programma" $L; esito $? "$chi: al secondo avvio non chiede niente"
      c "prova dopo il riavvio: tornati" "al secondo avvio tornano tutti" 60
    fi
    kill $vm $bt; wait $vm $bt 2>/dev/null
    grep -aE "programma|scaricato" $L $R | sed 's/^build.bt-programma-//'
    if grep -qaE "PANIC|ECCEZIONE" $L || grep -qE "SBAGLIATO|Traceback" $R; then echo "FALLITO $chi"; tail -5 $R; fail=1; fi
    kill $web 2>/dev/null; wait $web 2>/dev/null
  done
done
exit $fail
