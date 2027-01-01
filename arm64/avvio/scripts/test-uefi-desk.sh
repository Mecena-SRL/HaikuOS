#!/usr/bin/env bash
# La scrivania avviata da un firmware UEFI con solo ACPI: schermo del firmware (GOP), tablet e audio sul
# PCI Express, con registri oltre i 512 GB. Poi senza tablet. Servono le stesse cose di test-uefi.sh.
set -uo pipefail
cd "$(dirname "$0")/.."
bash scripts/disco.sh --features desk,tablet || exit 1
cp build/haikuos-arm64-kernel.img build/desk.img
fail=0

boot() { # $1 = nome, poi le schede: accende, fotografa, tocca il menu, fotografa
  local name=$1 dir pid
  shift
  LOG=build/uefi-$name.log
  dir=$(mktemp -d)
  rm -f "$LOG"
  timeout 110 qemu-system-aarch64 -M virt,gic-version=3 -cpu cortex-a72 -smp 4 -m 1G -display none -serial "file:$LOG" \
    -bios /usr/share/qemu-efi-aarch64/QEMU_EFI.fd -snapshot -drive if=none,id=d,format=raw,file=build/desk.img \
    -device virtio-blk-device,drive=d -device ramfb "$@" -qmp "unix:$dir/q,server=on,wait=off" >/dev/null 2>&1 </dev/null &
  pid=$!
  python3 - "$dir" "$LOG" "$name" <<'PY' || fail=1
import json, socket, sys, time
d, log, name = sys.argv[1:4]
s = socket.socket(socket.AF_UNIX)
for _ in range(100):
    try: s.connect(d + "/q"); break
    except OSError: time.sleep(0.05)
f = s.makefile("rw"); f.readline()
def cmd(execute, **args):
    f.write(json.dumps({"execute": execute, "arguments": args}) + "\n"); f.flush()
    while True:
        r = json.loads(f.readline())
        if "error" in r: sys.exit(f"FALLITO {name}: QMP {execute} {r['error']}")
        if "return" in r: return r["return"]
def wait(what, secs):
    for _ in range(secs * 10):
        try:
            if what in open(log, errors="replace").read(): return
        except FileNotFoundError: pass
        time.sleep(0.1)
def shot(n):
    cmd("screendump", filename=f"{d}/{n}")
    w, h, px = (lambda p: (*map(int, p[1].split()), p[3]))(open(f"{d}/{n}", "rb").read().split(b"\n", 3))
    return w, h, px
bad = 0
def ok(good, what):
    global bad
    print(("OK    " if good else "FALLITO ") + name + ": " + what); bad |= not good
cmd("qmp_capabilities")
wait("scrivania ARM64: avvio", 80)
for _ in range(20): # finché è disegnata
    time.sleep(1)
    w, h, a = shot("a")
    colors = len({a[i:i + 3] for i in range(0, len(a), 111)})
    if colors > 50: break
ok(colors > 50, f"schermo {w}x{h}, {colors} colori")
if name == "desk":
    top = max(r["address"] for b in cmd("query-pci") for dev in b["devices"] for r in dev["regions"])
    ok(top >= 1 << 39, f"schede con registri a {top:#x}, oltre i 512 GB")
    time.sleep(2); _, _, a = shot("a")
    cmd("input-send-event", events=[{"type": "abs", "data": {"axis": "x", "value": 1500}}, {"type": "abs", "data": {"axis": "y", "value": 31000}}, {"type": "btn", "data": {"down": True, "button": "left"}}])
    cmd("input-send-event", events=[{"type": "btn", "data": {"down": False, "button": "left"}}])
    wait("[touch] up", 20)
    for _ in range(20):
        time.sleep(1); _, _, b = shot("b")
        diff = sum(a[i:i + 3] != b[i:i + 3] for i in range(0, len(a), 111)) * 111 / len(a)
        if diff > 0.2: break
    ok(diff > 0.2, f"il tocco apre il menu ({diff:.0%} dello schermo cambia)")
sys.exit(bad)
PY
  kill $pid 2>/dev/null
  wait $pid 2>/dev/null
  rm -r "$dir"
}

check() { if grep -aqE "$1" "$LOG"; then echo "OK    $1"; else echo "FALLITO $1"; fail=1; fi; }

boot desk -device virtio-keyboard-pci -device virtio-tablet-pci -audiodev none,id=a \
  -device virtio-sound-pci,audiodev=a -device intel-hda -device hda-duplex,audiodev=a
check "\[avvio\] device tree ricavato da ACPI"
check "\[ok\] schermo del firmware: schermo attivo"
check "\[ok\] audio Audio virtuale: 2 porte"
check "\[ok\] audio HDA virtuale: 2 porte"
if grep -aqE "ERRORE|\[errore\]|PANIC" "$LOG"; then echo "FALLITO errori nel seriale"; fail=1; fi

boot muto
check "niente per comandare la scrivania: mouse e tastiera USB si possono collegare adesso"
exit $fail
