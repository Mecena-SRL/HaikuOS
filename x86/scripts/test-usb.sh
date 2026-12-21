#!/usr/bin/env bash
# USB a atomi di protocollo e porte seriali in QEMU (docs/atomic-protocols.md, §9).
# xHCI con tastiera, mouse, disco USB (immagine da 1 MB), un adattatore seriale FTDI (vendor:
# atomo grezzo) e una scheda audio USB (solo riconosciuta). COM1-3 presenti, COM4 assente.
# Compila con la feature `usb-test`, poi rimette l'immagine normale.
set -uo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"
KERNEL_FEATURES=usb-test bash scripts/build.sh >/dev/null 2>&1 || { echo "FALLITO build"; exit 1; }
rm -f build/usb.log build/usb-com2.log build/usb-com3.log build/qmp-usb.sock
# Disco USB: settore 0 con etichetta OEM "HAIKUUSB" e firma 0x55AA.
python3 - <<'EOF'
img = bytearray(1 << 20)
img[0:3] = b"\xEB\x3C\x90"
img[3:11] = b"HAIKUUSB"
img[510:512] = b"\x55\xAA"
for k in range(1, 256):  # primo byte del settore k = k (prova di lettura da 128 KB)
    img[k * 512] = k
open("build/usb-disk.img", "wb").write(img)
EOF
# Area di prova marcata: la prova dei dischi scriverebbe lì, ma il disco USB è in sola lettura.
python3 scripts/blk-area.py build/usb-disk.img 1024 512 >/dev/null

# Un tasto e un movimento del mouse, arrivano ai dispositivi USB (gli ultimi gestori attivi).
send_input() { # $1 = socket QMP
python3 - "$1" <<'EOF'
import json, socket, sys, time
s = socket.socket(socket.AF_UNIX); s.connect(sys.argv[1])
f = s.makefile("rw")
f.readline()
def cmd(c):
    # Salta gli eventi asincroni: aspetta la risposta al comando.
    f.write(json.dumps(c) + "\n"); f.flush()
    while True:
        r = json.loads(f.readline())
        if "return" in r or "error" in r:
            return r
cmd({"execute": "qmp_capabilities"})
for down in (True, False):
    cmd({"execute": "input-send-event", "arguments": {"events": [
        {"type": "key", "data": {"down": down, "key": {"type": "qcode", "data": "a"}}}]}})
    time.sleep(0.3)
cmd({"execute": "input-send-event", "arguments": {"events": [
    {"type": "rel", "data": {"axis": "x", "value": 10}},
    {"type": "rel", "data": {"axis": "y", "value": -5}}]}})
time.sleep(0.5)
cmd({"execute": "input-send-event", "arguments": {"events": [
    {"type": "btn", "data": {"down": True, "button": "left"}}]}})
time.sleep(0.5)
EOF
}
wait_boot() { # $1 = log: fino alla scrivania o al panico
  for _ in $(seq 1 180); do
    grep -qF -e "[ok] framebuffer VBE con desktop" -e "Sistema fermo" -e "[PANIC]" "$1" 2>/dev/null && return
    sleep 0.5
  done
}

timeout 120 qemu-system-x86_64 -smp 2 -m 256M -display none -device VGA,vgamem_mb=64 -no-reboot \
  -drive file=build/haikuos.img,format=raw,if=ide,index=0,media=disk \
  -device qemu-xhci,id=xhci,p2=8,p3=8 \
  -device usb-kbd,bus=xhci.0,id=ukbd -device usb-mouse,bus=xhci.0,id=umouse \
  -drive file=build/usb-disk.img,format=raw,if=none,id=udisk -device usb-storage,bus=xhci.0,drive=udisk \
  -chardev null,id=ftdi -device usb-serial,bus=xhci.0,chardev=ftdi,always-plugged=on \
  -audiodev none,id=snd -device usb-audio,bus=xhci.0,audiodev=snd \
  -serial file:build/usb.log -serial file:build/usb-com2.log -serial file:build/usb-com3.log \
  -qmp unix:build/qmp-usb.sock,server,nowait &
QEMU_PID=$!

wait_boot build/usb.log
sleep 2
send_input build/qmp-usb.sock
kill "$QEMU_PID" 2>/dev/null
wait "$QEMU_PID" 2>/dev/null

echo "--- seriale (righe USB e seriali) ---"
grep -aE "^\[(usb|usb-reg|usb-hid|seriale)\]|usb0|USB HID|PANIC" build/usb.log
echo "--- COM2 ---"
cat build/usb-com2.log
echo "--- verifica ---"
fail=0
check() { # $1 = file, $2 = riga attesa
  if grep -aqF "$2" "$1"; then echo "OK    $2"; else echo "FALLITO $2"; fail=1; fi
}
L=build/usb.log
check $L "[seriale] COM1 (0x3f8): 16550A (FIFO 16 byte), loopback ok, linee modem ok"
check $L "[seriale] COM2 (0x2f8): 16550A (FIFO 16 byte), loopback ok"
check $L "[seriale] COM3 (0x3e8): 16550A"
check $L "[seriale] COM4 (0x2e8): assente"
check $L "[seriale] COM2: riga di prova scritta"
check build/usb-com2.log "HaikuOS: riga di prova via Serial (16550)"
check $L "richieste rifiutate 0"
check $L "[usb] piano if 0 tastiera: pronto - controllo interrupt-in descrittore-hid sottoclasse-boot hid-tastiera-boot"
check $L "[usb] piano if 0 mouse: pronto - controllo interrupt-in descrittore-hid sottoclasse-boot hid-mouse-boot"
check $L "[usb] piano if 0 mass storage: pronto - controllo bulk-in bulk-out msc-bulk-only scsi"
check $L "[usb] disco USB: \"QEMU\" \"QEMU HARDDISK\", 2048 blocchi da 512 byte"
check $L "[usb] disco USB: settore 0 letto, firma 0x55AA presente, etichetta HAIKUUSB"
check $L "[usb] piano if 0 vendor: pronto - controllo bulk-in bulk-out grezzo"
check $L "nessun significato assegnato"
check $L "audio: riconosciuto, non attivo"
check $L "[blk] usb0: QEMU"
check $L "[usb] prova: 256 settori letti in 2 comandi, contenuto ok"
check $L "[errore] usb0: prova nell'area: ReadOnly"
if grep -aqF "[blk] usb0: area di prova" $L; then echo "FALLITO scrittura sul disco USB"; fail=1; fi
check $L "[usb-reg] haiku-usb-registro 1"
check $L "[usb-reg] usb 0627:0001"
check $L "[usb-reg] cap blocchi 2048x512"
check $L "[ok] USB HID: 2 tra tastiere e mouse"
check $L "[usb-hid] tastiera: rapporto 00 00 04"
check $L "[usb-hid] mouse: rapporto"
if grep -aqF "[PANIC]" $L; then echo "FALLITO panico"; fail=1; fi
# Due avvii insieme, sulla stessa immagine senza modificarla (-snapshot).
# 1) Disco e rete USB sullo stesso controller: il disco lo lascia alla rete (un solo padrone).
# 2) Hub in fila: tastiera e disco sul primo, mouse sul secondo.
N=build/usb-disk-net.log
H=build/usb-hub.log
rm -f $N $H build/qmp-hub.sock
vm() { # opzioni di QEMU
  timeout 120 qemu-system-x86_64 -snapshot -smp 2 -m 256M -display none -device VGA,vgamem_mb=64 -no-reboot -nic none \
    -drive file=build/haikuos.img,format=raw,if=ide,index=0,media=disk \
    -drive file=build/usb-disk.img,format=raw,if=none,id=udisk "$@"
}
vm -device qemu-xhci,id=xhci -device usb-storage,bus=xhci.0,drive=udisk \
  -netdev user,id=n0 -device usb-net,netdev=n0,bus=xhci.0 -serial file:$N &
NET_PID=$!
vm -device qemu-xhci,id=xhci,p2=4,p3=4 -device usb-hub,bus=xhci.0,port=1 \
  -device usb-kbd,bus=xhci.0,port=1.1 -device usb-storage,bus=xhci.0,port=1.2,drive=udisk \
  -device usb-hub,bus=xhci.0,port=1.3 -device usb-mouse,bus=xhci.0,port=1.3.4 \
  -serial file:$H -qmp unix:build/qmp-hub.sock,server,nowait &
HUB_PID=$!
wait_boot $H
sleep 2
send_input build/qmp-hub.sock
wait_boot $N
kill "$NET_PID" "$HUB_PID" 2>/dev/null
wait "$NET_PID" "$HUB_PID" 2>/dev/null
check $N "[usb] disco USB spento: il controller serve ad altri dispositivi"
check $N "(usb-net)"
echo "--- hub ---"
grep -aE "^\[(usb|usb-hid)\]|usb0|USB HID|PANIC|cap porte" $H
check $H "[usb] piano if 0 hub: pronto - controllo interrupt-in hub"
check $H "[usb-reg] cap porte 8"
check $H ".1: 0627:0001 \"QEMU USB Keyboard\""
check $H ".3.4: 0627:0001 \"QEMU USB Mouse\""
check $H "[usb] disco USB: settore 0 letto, firma 0x55AA presente, etichetta HAIKUUSB"
check $H "[usb] prova: 256 settori letti in 2 comandi, contenuto ok"
check $H "[ok] USB HID: 2 tra tastiere e mouse"
check $H "[usb-hid] tastiera: rapporto 00 00 04"
check $H "[usb-hid] mouse: rapporto 00 0a fb"
if grep -aqF "[PANIC]" $N $H; then echo "FALLITO panico"; fail=1; fi
# Immagine normale per gli altri test.
bash scripts/build.sh >/dev/null 2>&1
exit $fail
