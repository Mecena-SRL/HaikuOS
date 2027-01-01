#!/usr/bin/env bash
# USB a atomi di protocollo e porte seriali in QEMU (docs/atomic-protocols.md, §9).
# xHCI con tastiera, mouse, disco USB (immagine da 1 MB), un adattatore seriale FTDI (la
# apre `test-usb-seriale.sh`) e una scheda audio USB. COM1-3 presenti, COM4 assente. Poi, a scrivania aperta, la
# tastiera si stacca e se ne collega un'altra a un secondo controller, vuoto all'avvio.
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
open("build/usb-disk.img", "wb").write(img)
EOF

timeout 120 qemu-system-x86_64 -smp 2 -m 256M -display none -device VGA,vgamem_mb=64 -no-reboot \
  -drive file=build/haikuos.img,format=raw,if=ide,index=0,media=disk \
  -device qemu-xhci,id=xhci,p2=8,p3=8 -device qemu-xhci,id=vuoto \
  -device usb-kbd,bus=xhci.0,id=ukbd -device usb-mouse,bus=xhci.0,id=umouse \
  -drive file=build/usb-disk.img,format=raw,if=none,id=udisk -device usb-storage,bus=xhci.0,drive=udisk \
  -chardev null,id=ftdi -device usb-serial,bus=xhci.0,chardev=ftdi,always-plugged=on \
  -audiodev none,id=snd -device usb-audio,bus=xhci.0,audiodev=snd \
  -serial file:build/usb.log -serial file:build/usb-com2.log -serial file:build/usb-com3.log \
  -qmp unix:build/qmp-usb.sock,server,nowait &
QEMU_PID=$!

for _ in $(seq 1 180); do
  grep -qF -e "[ok] framebuffer VBE con desktop" -e "Sistema fermo" -e "[PANIC]" build/usb.log 2>/dev/null && break
  sleep 0.5
done
sleep 2
# Un tasto e un movimento del mouse, arrivano ai dispositivi USB (gli ultimi gestori attivi).
python3 - <<'EOF'
import json, socket, time
s = socket.socket(socket.AF_UNIX); s.connect("build/qmp-usb.sock")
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
def key(k):
    for down in (True, False):
        cmd({"execute": "input-send-event", "arguments": {"events": [
            {"type": "key", "data": {"down": down, "key": {"type": "qcode", "data": k}}}]}})
        time.sleep(0.3)
key("a")
cmd({"execute": "input-send-event", "arguments": {"events": [
    {"type": "rel", "data": {"axis": "x", "value": 10}},
    {"type": "rel", "data": {"axis": "y", "value": -5}}]}})
time.sleep(0.5)
cmd({"execute": "input-send-event", "arguments": {"events": [
    {"type": "btn", "data": {"down": True, "button": "left"}}]}})
time.sleep(0.5)
cmd({"execute": "device_del", "arguments": {"id": "ukbd"}})
time.sleep(1)
print(cmd({"execute": "device_add", "arguments": {"driver": "usb-kbd", "bus": "vuoto.0", "id": "due"}}))
time.sleep(2)
key("b")
time.sleep(0.5)
# Un hub con una tastiera dietro, attaccato a macchina accesa; poi via l'hub, e lei con lui.
print(cmd({"execute": "device_add", "arguments": {"driver": "usb-hub", "bus": "vuoto.0", "port": "3", "id": "hub"}}))
print(cmd({"execute": "device_add", "arguments": {"driver": "usb-kbd", "bus": "vuoto.0", "port": "3.2", "usb_version": 1, "id": "tre"}}))
time.sleep(3)
key("c")
cmd({"execute": "device_del", "arguments": {"id": "hub"}})
time.sleep(1)
EOF
kill "$QEMU_PID" 2>/dev/null
wait "$QEMU_PID" 2>/dev/null

echo "--- seriale (righe USB e seriali) ---"
grep -aE "^\[(usb|usb-reg|usb-hid|seriale)\]|USB HID|PANIC" build/usb.log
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
check $L "[ok] seriale usb1 \"QEMU USB SERIAL\" (Ftdi)"
check $L "audio: riconosciuto, non attivo"
check $L "[usb-reg] haiku-usb-registro 1"
check $L "[usb-reg] usb 0627:0001"
check $L "[usb-reg] cap blocchi 2048x512"
check $L "[ok] USB HID: 2 tra tastiere e mouse"
check $L "[usb-hid] tastiera: rapporto 00 00 04"
check $L "[usb-hid] mouse: rapporto"
check $L "[usb] staccato un dispositivo"
check $L "[usb-hid] tastiera: rapporto 00 00 05"
# Porta 3 del bus di QEMU: per il controller è la 7, dopo le quattro USB 3.
check $L "[ok] hub USB alla porta 7: 8 porte"
check $L "[usb-hid] tastiera: rapporto 00 00 06"
if [ "$(grep -acF "[usb] staccato un dispositivo" $L)" -ge 2 ]; then echo "OK    hub staccato"; else echo "FALLITO hub staccato"; fail=1; fi
if grep -aqF "[PANIC]" $L; then echo "FALLITO panico"; fail=1; fi
# Immagine normale per gli altri test.
bash scripts/build.sh >/dev/null 2>&1
exit $fail
