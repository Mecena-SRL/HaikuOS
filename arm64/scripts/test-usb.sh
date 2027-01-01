#!/usr/bin/env bash
# La scrivania ARM64 comandata dall'USB (xHCI sul PCI): tastiera dietro un hub, mouse e due controller
# di gioco finti (Xbox 360 e uno che si descrive da sé) e un ricevitore senza protocollo boot, poi il mouse si stacca e si attacca un puntatore assoluto. `uefi`: avviata da firmware con solo ACPI, come un server
# (servono le cose di avvio/scripts/test-uefi.sh). PRONTO=1 per non ricompilare. KEEP=prefisso tiene le foto.
set -uo pipefail
cd "$(dirname "$0")/.."
if [ "${1:-}" = uefi ]; then
  LOG=build-usb-uefi.log
  [ -n "${PRONTO:-}" ] || bash avvio/scripts/disco.sh --features desk,tablet || exit 1
  boot="-m 1G -bios /usr/share/qemu-efi-aarch64/QEMU_EFI.fd -snapshot -drive if=none,id=d,format=raw,file=avvio/build/haikuos-arm64-kernel.img -device virtio-blk-device,drive=d"
else
  LOG=build-usb.log
  [ -n "${PRONTO:-}" ] || cargo build --release --features desk,tablet || exit 1
  boot="-m 256M -kernel target/aarch64-unknown-none/release/haiku-arm64"
fi
D=$(mktemp -d)
# I controller finti li muove la prova, scrivendo in un tubo.
for k in x360 hid; do
  mkfifo "$D/$k"
  python3 ../x86/scripts/usb-pad-finto.py $k "$D/$k.sock" <>"$D/$k" >/dev/null &
done
# Un ricevitore senza fili: tastiera e mouse in un'interfaccia sola, senza protocollo boot.
mkfifo "$D/tasti"
python3 ../x86/scripts/usb-tocco-finto.py "$D/tasti.sock" tasti <>"$D/tasti" >/dev/null &
for _ in $(seq 50); do [ -S "$D/x360.sock" ] && [ -S "$D/hid.sock" ] && [ -S "$D/tasti.sock" ] && break; sleep 0.1; done
rm -f "$LOG"
# Un thread solo per tutti i core: con più d'uno `device_add` di QEMU 8.2 può non tornare mai, perché
# aspetta che i core escano dall'emulazione e i nostri, che girano sempre (`wfe` lì non dorme), non lo fanno.
# shellcheck disable=SC2086
timeout -k 5 170 qemu-system-aarch64 -M virt,gic-version=3 -cpu cortex-a72 -smp 4 -accel tcg,thread=single -display none -serial "file:$LOG" $boot -device ramfb \
  -device qemu-xhci,id=x,p2=8,p3=8 -device usb-hub,bus=x.0,port=1,id=hub -device usb-kbd,bus=x.0,port=1.2,id=kbd \
  -device usb-mouse,bus=x.0,port=2,id=mouse \
  -chardev "socket,id=c1,path=$D/x360.sock" -device usb-redir,chardev=c1,bus=x.0,port=4 \
  -chardev "socket,id=c2,path=$D/hid.sock" -device usb-redir,chardev=c2,bus=x.0,port=5 \
  -chardev "socket,id=c3,path=$D/tasti.sock" -device usb-redir,chardev=c3,bus=x.0,port=6 -qmp "unix:$D/q,server=on,wait=off" >/dev/null 2>&1 </dev/null &
pid=$!
python3 - "$D" "$LOG" <<'PY'
import json, os, shutil, socket, sys, time
d, log = sys.argv[1:3]
s = socket.socket(socket.AF_UNIX); s.settimeout(30)
for _ in range(100):
    try: s.connect(d + "/q"); break
    except OSError: time.sleep(0.05)
f = s.makefile("rw"); f.readline()
def cmd(execute, **args):
    f.write(json.dumps({"execute": execute, "arguments": args}) + "\n"); f.flush()
    while True:
        r = json.loads(f.readline())
        if "error" in r: sys.exit(f"FALLITO QMP {execute} {r['error']}")
        if "return" in r: return
def send(*ev):
    cmd("input-send-event", events=[{"type": t, "data": v} for t, v in ev]); time.sleep(0.15)
def key(k):
    for down in True, False: send(("key", {"down": down, "key": {"type": "qcode", "data": k}}))
def click():
    for down in True, False: send(("btn", {"down": down, "button": "left"}))
def text():
    return open(log, errors="replace").read() if os.path.exists(log) else ""
def wait(what, secs=20):
    end = time.time() + secs
    while time.time() < end:
        if what in text(): return True
        time.sleep(0.1)
    return False
def shot():
    cmd("screendump", filename=d + "/s")
    return open(d + "/s", "rb").read().split(b"\n", 3)[3]
def diff(a, b): return sum(a[i:i + 3] != b[i:i + 3] for i in range(0, len(a), 111)) * 111 / len(a)
bad = 0
def ok(good, what):
    global bad
    print(("OK    " if good else "FALLITO ") + what); bad |= not good
    if os.environ.get("KEEP"): shutil.copy(d + "/s", f"{os.environ['KEEP']}-{what.split()[0]}.ppm")
def becomes(test, secs=20): # finché lo schermo soddisfa `test`
    end = time.time() + secs
    while True:
        v = diff(base, shot())
        if test(v) or time.time() > end: return v
        time.sleep(0.5)
cmd("qmp_capabilities")
if not wait("scrivania ARM64: avvio", 90): sys.exit("FALLITO la scrivania non parte")
wait("controller xHCI", 20)
base = shot()
for _ in range(40): # ferma da due secondi
    time.sleep(2); new = shot()
    if len({new[i:i + 3] for i in range(0, len(new), 111)}) > 50 and diff(base, new) < 0.001: break
    base = new
key("meta_l")
v = becomes(lambda v: v > 0.2); ok(v > 0.2, f"tastiera: Super apre il menu ({v:.0%} dello schermo cambia)")
key("esc")
v = becomes(lambda v: v < 0.05); ok(v < 0.05, f"esc: il menu si chiude ({v:.0%})")
# Nell'angolo in basso a sinistra, poi sul pulsante del menu.
for _ in range(20): send(("rel", {"axis": "x", "value": -100}), ("rel", {"axis": "y", "value": 100}))
send(("rel", {"axis": "x", "value": 12}), ("rel", {"axis": "y", "value": -12}))
click()
v = becomes(lambda v: v > 0.2); ok(v > 0.2, f"mouse: un clic apre il menu ({v:.0%})")
key("esc"); becomes(lambda v: v < 0.05)
for k in "x360", "hid":
    def pad(what):
        with open(f"{d}/{k}", "w") as p: p.write(what + "\n")
        time.sleep(0.3)
    pad("premi guida"); pad("lascia")
    v = becomes(lambda v: v > 0.2); ok(v > 0.2, f"{k}: il pulsante centrale apre il menu ({v:.0%})")
    pad("premi b"); pad("lascia")
    v = becomes(lambda v: v < 0.05); ok(v < 0.05, f"{k}-b: il menu si chiude ({v:.0%})")
def radio(*b): # un report del ricevitore
    with open(f"{d}/tasti", "w") as p: p.write(bytes(b).hex() + "\n")
    time.sleep(0.15)
def tasto(mod, usage=None):
    m = bytearray(15)
    if usage: m[usage >> 3] |= 1 << (usage & 7)
    radio(1, mod, *m); radio(1, 0, *bytes(15))
tasto(8)
v = becomes(lambda v: v > 0.2); ok(v > 0.2, f"senza-boot: Super apre il menu ({v:.0%})")
tasto(0, 0x29)
v = becomes(lambda v: v < 0.05); ok(v < 0.05, f"senza-boot-esc: il menu si chiude ({v:.0%})")
sposta = lambda x, y, b=0: radio(2, b, *x.to_bytes(2, "little", signed=True), *y.to_bytes(2, "little", signed=True), 0)
for _ in range(4): sposta(-500, 500)
sposta(12, -12); sposta(0, 0, 1); sposta(0, 0)
v = becomes(lambda v: v > 0.2); ok(v > 0.2, f"senza-boot-mouse: un clic apre il menu ({v:.0%})")
tasto(0, 0x29); becomes(lambda v: v < 0.05)
cmd("device_del", id="mouse")
ok(wait("[usb] staccato"), "staccato il mouse")
cmd("device_add", driver="usb-tablet", bus="x.0", port="3", id="tab")
ok(wait("puntatore assoluto USB"), "attaccato un puntatore assoluto a macchina accesa")
send(("abs", {"axis": "x", "value": 1000}), ("abs", {"axis": "y", "value": 31500}))
click()
v = becomes(lambda v: v > 0.2); ok(v > 0.2, f"puntatore: il tocco apre il menu ({v:.0%})")
sys.exit(bad)
PY
fail=$?
kill $(jobs -p) 2>/dev/null
wait 2>/dev/null
rm -r "$D"
grep -a "USB\|\[usb\]\|controller di gioco" "$LOG"
check() { if grep -aqE "$1" "$LOG"; then echo "OK    $1"; else echo "FALLITO $1"; fail=1; fi; }
check "\[ok\] hub USB alla porta 9: 8 porte"
check "\[ok\] tastiera USB"
check "\[ok\] mouse USB"
check "\[ok\] mouse o tastiera USB senza protocollo boot"
check "\[ok\] controller di gioco: .*Xbox 360"
check "\[ok\] USB: 1 controller xHCI, 5 dispositivi per la scrivania"
if grep -aqE "ERRORE|\[errore\]|PANIC" "$LOG"; then echo "FALLITO errori nel seriale"; fail=1; fi
exit $fail
