#!/usr/bin/env bash
# Lo stesso kernel su macchine diverse (docs/arm64-avvio.md): immagine «Image», device tree in x0, RAM,
# GIC, seriale e virtio dove dice lui. Xilinx Versal (RAM da 0, GICv3 a 0xF9000000, seriale a
# 0xFF000000) col tocco, e QEMU virt con tanta RAM e col kernel caricato altrove.
set -uo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"
cargo build --release || exit 1
IMG=build-kernel.img
python3 scripts/immagine.py target/aarch64-unknown-none/release/haiku-arm64 "$IMG" || exit 1
fail=0
QPID=

boot() { # $1 = nome, $2 = riga a cui fermarsi, poi gli argomenti di QEMU
  local name=$1 last=$2 log=build-scheda-$1.log
  shift 2
  rm -f "$log"
  timeout 60 qemu-system-aarch64 "$@" -nographic > "$log" 2>&1 </dev/null &
  QPID=$!
  while kill -0 $QPID 2>/dev/null && ! grep -qF "$last" "$log"; do sleep 0.2; done
}

stop() {
  kill $QPID 2>/dev/null
  wait $QPID 2>/dev/null
}

check() { # $1 = nome, $2 = riga attesa (regex estesa)
  if grep -qE "$2" "build-scheda-$1.log"; then echo "OK    $1: $2"; else echo "FALLITO $1: $2"; fail=1; fi
}

common() {
  for r in "MMU attiva" "timer con interrupt: 3 tick" "app in EL0: quote dal monolite, kernel non raggiungibile" \
    "app da file ELF in EL0" "organizzatore, 4 thread in corso" "\[ok\] scheduler: "; do check "$1" "$r"; done
  if grep -qE "ERRORE|\[errore\]|\[PANIC\]" "build-scheda-$1.log"; then echo "FALLITO $1: errori nel seriale"; fail=1; fi
}

END="tablet virtio-input"

# 1. Un'altra scheda.
SOCK=$(mktemp -u /tmp/qmp-XXXX.sock)
boot versal "tablet trovato" -M xlnx-versal-virt -m 2G -kernel "$IMG" -global virtio-mmio.force-legacy=false \
  -device virtio-tablet-device -qmp "unix:$SOCK,server=on,wait=off"
python3 - "$SOCK" <<'PY'
import json, socket, sys, time
s = socket.socket(socket.AF_UNIX); s.connect(sys.argv[1]); f = s.makefile('rw')
f.readline()
def cmd(execute, **args):
    f.write(json.dumps({"execute": execute, "arguments": args}) + "\n"); f.flush(); f.readline()
    time.sleep(0.4)
cmd("qmp_capabilities")
cmd("input-send-event", events=[{"type":"abs","data":{"axis":"x","value":16000}},{"type":"abs","data":{"axis":"y","value":8000}},{"type":"btn","data":{"down":True,"button":"left"}}])
cmd("input-send-event", events=[{"type":"btn","data":{"down":False,"button":"left"}}])
PY
stop
rm -f "$SOCK"
check versal "scheda: RAM da 0x0000000000000000, GICv3 a 0x00000000f9000000, seriale a 0x00000000ff000000 \(interrupt 50\), kernel a 0x0000000000200000"
check versal "RAM dal device tree: 2048 MB"
check versal "core attivi: 2"
check versal "\[touch\] down 0 312 117"
check versal "\[touch\] up 0"
common versal

# 2. QEMU virt come la avvia un firmware: Image, device tree in x0, 4 GB di RAM.
boot virt "$END" -M virt -cpu cortex-a72 -smp 4 -m 4G -kernel "$IMG"
stop
check virt "RAM dal device tree: 4096 MB"
common virt

# 3. Caricato altrove, a cavallo di due GB, da EL2 con GICv3.
boot altrove "$END" -M virt,gic-version=3,virtualization=on -cpu neoverse-n2 -smp 12,sockets=2 -m 2G \
  -device loader,file="$IMG",addr=0x7fe00000,cpu-num=0,force-raw=on
stop
check altrove "kernel a 0x000000007fe00000"
check altrove "core attivi: 12"
common altrove

# 4. Indirizzo che il protocollo non ammette: si ferma e lo dice.
boot storto "non multiplo di 2 MB" -M virt -cpu cortex-a72 -m 1G -device loader,file="$IMG",addr=0x50003000,cpu-num=0,force-raw=on
stop
check storto "non multiplo di 2 MB: fermo"

# 5. Seriale 16550 (mini UART della Raspberry Pi 3), da un alias e dietro le `ranges` del bus. Quella
# scheda non ha un GIC: il kernel lo dice e si ferma. Serve dtc (device-tree-compiler).
dtc -q -I dts -O dtb -o build-pi3.dtb - <<'DTS' || exit 1
/dts-v1/;
/ { #address-cells=<1>; #size-cells=<1>; compatible="raspberrypi,3-model-b";
 aliases { serial1="/soc/serial@7e215040"; };
 chosen { stdout-path="serial1:115200n8"; };
 memory@0 { device_type="memory"; reg=<0 0x3b400000>; };
 soc { compatible="simple-bus"; #address-cells=<1>; #size-cells=<1>; ranges=<0x7e000000 0x3f000000 0x01000000>;
  serial@7e201000 { compatible="arm,pl011","arm,primecell"; reg=<0x7e201000 0x200>; };
  serial@7e215040 { compatible="brcm,bcm2835-aux-uart"; reg=<0x7e215040 0x40>; };
 };
};
DTS
rm -f build-scheda-pi3.log
timeout 60 qemu-system-aarch64 -M raspi3b -kernel "$IMG" -dtb build-pi3.dtb -display none -serial null \
  -serial file:build-scheda-pi3.log </dev/null >/dev/null 2>&1 &
QPID=$!
for _ in $(seq 100); do grep -qsF "nessun GIC" build-scheda-pi3.log && break; sleep 0.2; done
stop
check pi3 "seriale 16550 a 0x000000003f215040"
check pi3 "MMU attiva"
check pi3 "nessun GIC nel device tree: niente timer, fermo"
exit $fail
