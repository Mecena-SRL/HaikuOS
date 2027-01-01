#!/usr/bin/env bash
# Controller di gioco USB in QEMU (docs/peripheral-classes.md): tre finti (`usb-pad-finto.py`: Xbox 360, Switch Pro
# e uno senza marca) attaccati e staccati a macchina accesa. Il centrale apre l'Indice, `B` lo chiude, la leva destra
# muove il puntatore, il grilletto sinistro apre il menu, e un controller staccato non lascia tasti premuti.
# Usa build/haikuos.img (scripts/build.sh). Requisiti: qemu-system-x86_64 con usb-redir, python3 con PIL.
# Schermate in build/controller.
set -uo pipefail
cd "$(dirname "$0")/.."
[ -f build/haikuos.img ] || bash scripts/build.sh >/dev/null || exit 1
D=build/controller; rm -rf $D; mkdir -p $D
D=$D python3 - <<'P'
import json, os, socket, subprocess, sys, time
from PIL import Image, ImageChops
D = os.environ["D"]; W, H = 1280, 800
KINDS = ["x360", "pro", "hid"]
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
def detto(k): return open(f"{D}/{k}.txt").read()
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
    def cambia(a, b, r=(0, 60, W, H)):
        """Quanta parte del riquadro `r` è cambiata, in millesimi."""
        d = ImageChops.difference(a.crop(r), b.crop(r)).convert("L").point(lambda v: 255 * (v > 12))
        return d.histogram()[255] * 1000 // (d.width * d.height)
    def di(k, *w, dopo=0.0):
        pad[k].stdin.write(" ".join(map(str, w)) + "\n"); pad[k].stdin.flush(); time.sleep(dopo)
    def premi(k, n): di(k, "premi", n, dopo=0.12); di(k, "lascia", dopo=1.2)
    cmd("qmp_capabilities")
    # Si entra col controller: `A` è Invio.
    cmd("device_add", {"driver": "usb-redir", "id": "ux360", "chardev": "x360", "bus": "xhci.0"})
    ok("Xbox 360 riconosciuto", aspetta(lambda: "controller di gioco: Xbox 360, con vibrazione" in log()))
    ok("inizio e luce del primo giocatore", aspetta(lambda: "inizio" in detto("x360") and "fuori 01 03 06" in detto("x360"), 5))
    premi("x360", "a"); ok("A entra", aspetta(lambda: "[ok] accesso" in log())); time.sleep(1.5)
    for k, nome in (("x360", None), ("pro", "Switch Pro, con vibrazione"), ("hid", "HID")):
        if nome:
            cmd("device_add", {"driver": "usb-redir", "id": "u" + k, "chardev": k, "bus": "xhci.0"})
            ok(f"{k}: riconosciuto", aspetta(lambda: f"controller di gioco: {nome}" in log()))
            time.sleep(4 if k == "pro" else 0.5)
        a = foto(f"{k}-1"); premi(k, "guida"); b = foto(f"{k}-2")
        ok(f"{k}: il centrale apre l'Indice", cambia(a, b) > 100)
        premi(k, "b"); c = foto(f"{k}-3")
        ok(f"{k}: B lo chiude", cambia(a, c) < 5)
        di(k, "destra", 1, 0.4, dopo=0.35); di(k, "lascia", dopo=0.8); d = foto(f"{k}-4")
        ok(f"{k}: la leva destra muove il puntatore", (b := ImageChops.difference(c, d).crop((0, 60, W, H)).getbbox()) is not None and b[2] - b[0] > 300 and cambia(c, d) < 5)
        di(k, "destra", -1, -0.4, dopo=0.35); di(k, "lascia", dopo=0.5)
        cmd("device_del", {"id": "u" + k}); n = log().count("staccato un dispositivo"); ok(f"{k}: staccato", aspetta(lambda: log().count("staccato un dispositivo") > KINDS.index(k)))
    ok("Switch Pro: stretta di mano, taratura e modo intero", all(t in detto("pro") for t in ("stretta 2", "stretta 3", "stretta 4", "0x10 3d 60 00 00 09", "0x10 46 60 00 00 09", "comando 0x3 48", "comando 0x48 1", "comando 0x30 1")))
finally:
    q.terminate(); [p.kill() for p in pad.values()]; q.wait()
ok("nessun panico", "[PANIC]" not in log())
os.path.exists(f"{D}/s.ppm") and os.unlink(f"{D}/s.ppm")
sys.exit(esito)
P
