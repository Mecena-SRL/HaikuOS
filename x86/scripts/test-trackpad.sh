#!/usr/bin/env bash
# Trackpad di Apple in QEMU (docs/hardware-compatibility.md §7): due finti (`usb-pad-finto.py`: MacBook Pro 2012 e
# Magic Trackpad 2) coi dati grezzi delle dita. Un dito muove il puntatore, un tocco con due dita apre il menu, uno
# con un dito lo chiude, e anche la superficie schiacciata con due dita apre il menu.
# Usa build/haikuos.img (scripts/build.sh). Requisiti: qemu-system-x86_64 con usb-redir, python3 con PIL.
# Schermate in build/trackpad.
set -uo pipefail
cd "$(dirname "$0")/.."
[ -f build/haikuos.img ] || bash scripts/build.sh >/dev/null || exit 1
D=build/trackpad; rm -rf $D; mkdir -p $D
D=$D python3 - <<'P'
import json, os, socket, subprocess, sys, time
from PIL import Image, ImageChops
D = os.environ["D"]; W, H = 1280, 800
KINDS = ["mac", "magic"]
pad = {k: subprocess.Popen([sys.executable, "scripts/usb-pad-finto.py", k, f"{D}/{k}.sock"], stdin=subprocess.PIPE, stdout=open(f"{D}/{k}.txt", "w"), text=True) for k in KINDS}
while not all(os.path.exists(f"{D}/{k}.sock") for k in KINDS): time.sleep(0.1)
q = subprocess.Popen(["timeout", "240", "qemu-system-x86_64", "-snapshot", "-drive", "file=build/haikuos.img,format=raw,if=ide,index=0,media=disk", "-smp", "2", "-m", "768M",
    "-display", "none", "-no-reboot", "-serial", f"file:{D}/log", "-qmp", f"unix:{D}/qmp,server,nowait", "-vga", "none", "-device", f"virtio-gpu-pci,id=vgpu,xres={W},yres={H}",
    "-device", "qemu-xhci,id=xhci"] + sum((["-chardev", f"socket,id={k},path={D}/{k}.sock"] for k in KINDS), []), stderr=open(f"{D}/qemu.err", "w"))
esito = 0
def ok(nome, si):
    global esito
    print("OK   " if si else "FALLITO", nome, flush=True); esito |= not si
def log(): return open(f"{D}/log", errors="replace").read()
def aspetta(f, secondi=20):
    for _ in range(secondi * 5):
        if f(): return True
        time.sleep(0.2)
    return False
try:
    aspetta(lambda: os.path.exists(f"{D}/log") and "[desk] scrivania pronta" in log(), 100)
    s = socket.socket(socket.AF_UNIX); s.connect(f"{D}/qmp"); f = s.makefile("rw"); f.readline()
    def cmd(c, a=None):
        f.write(json.dumps({"execute": c, **({"arguments": a} if a else {})}) + "\n"); f.flush()
        while "return" not in (r := json.loads(f.readline())) and "error" not in r: pass
        if "error" in r: print("QMP:", r["error"]["desc"])
    def foto(n):
        cmd("screendump", {"filename": f"{D}/s.ppm", "device": "vgpu"})
        i = Image.open(f"{D}/s.ppm").convert("RGB"); i.save(f"{D}/{n}.png"); return i
    def cambia(a, b):
        """Il riquadro cambiato sotto la barra in alto."""
        return ImageChops.difference(a.crop((0, 60, W, H)), b.crop((0, 60, W, H))).convert("L").point(lambda v: 255 * (v > 12)).getbbox() or (0, 0, 0, 0)
    def dita(k, premuto, *at, dopo=0.012):
        pad[k].stdin.write(" ".join(["dita", str(premuto), *(f"{x},{y}" for x, y in at)]) + "\n"); pad[k].stdin.flush(); time.sleep(dopo)
    def strada(k, dx, dy, n=30):
        for i in range(n): dita(k, 0, (dx * i, 1000 + dy * i))
        dita(k, 0, dopo=0.8)
    def tocco(k, premuto, *at):
        dita(k, 0, *at, dopo=0.02); dita(k, premuto, *at, dopo=0.04); dita(k, 0, dopo=1.2)
    cmd("qmp_capabilities")
    cmd("send-key", {"keys": [{"type": "qcode", "data": "ret"}]}); aspetta(lambda: "[ok] accesso" in log()); time.sleep(1.5)
    UNO, DUE = [(0, 2000)], [(-900, 2000), (900, 2000)]
    for k in KINDS:
        n = log().count("dispositivo")
        cmd("device_add", {"driver": "usb-redir", "id": "u" + k, "chardev": k, "bus": "xhci.0"})
        if k == "magic":
            ok("magic: la prima volta rifiuta", aspetta(lambda: "rifiuta" in open(f"{D}/{k}.txt").read())); time.sleep(1)
            dita(k, 0, (0, 0), dopo=0.5)
        ok(f"{k}: dati grezzi", aspetta(lambda: "modo grezzo" in open(f"{D}/{k}.txt").read())); time.sleep(1)
        strada(k, *((20, -10) if k == "mac" else (-40, 10))); a = foto(f"{k}-1"); strada(k, 60, -20); b = foto(f"{k}-2"); x = cambia(a, b)
        ok(f"{k}: un dito muove il puntatore {x}", x[2] - x[0] > 60 and x[3] - x[1] > 20)
        tocco(k, 0, *DUE); c = foto(f"{k}-3"); x = cambia(b, c)
        ok(f"{k}: tocco con due dita, il menu {x}", x[2] - x[0] > 100 and x[3] - x[1] > 100)
        tocco(k, 0, (-2000, 2000)); strada(k, 0, 0, 2)
        cmd("send-key", {"keys": [{"type": "qcode", "data": "esc"}]}); time.sleep(1); d = foto(f"{k}-4"); x = cambia(b, d)
        ok(f"{k}: chiuso {x}", x[2] - x[0] < 60)
        tocco(k, 1, *DUE); e = foto(f"{k}-5"); x = cambia(d, e)
        ok(f"{k}: schiacciato con due dita, il menu {x}", x[2] - x[0] > 100 and x[3] - x[1] > 100)
        cmd("send-key", {"keys": [{"type": "qcode", "data": "esc"}]}); time.sleep(1)
        cmd("device_del", {"id": "u" + k}); ok(f"{k}: staccato", aspetta(lambda: log().count("staccato un dispositivo") > KINDS.index(k)))
finally:
    q.terminate(); [p.kill() for p in pad.values()]; q.wait()
ok("nessun panico", "[PANIC]" not in log())
os.path.exists(f"{D}/s.ppm") and os.unlink(f"{D}/s.ppm")
sys.exit(esito)
P
