#!/usr/bin/env python3
# Puntatore e trascinamento di una finestra in QEMU, per misurare i fotogrammi ricomposti.
# Uso: drag-qemu.py <cartella_output> [memoria, es. 256M]. Con 128M il compositore non ha
# memoria e il kernel disegna diretto: confronto delle righe "[budget]" della seriale.
import json, os, socket, subprocess, sys, time
from PIL import Image

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))  # x86/
OUT = sys.argv[1] if len(sys.argv) > 1 else os.path.join(ROOT, "build", "drag")
MEM = sys.argv[2] if len(sys.argv) > 2 else "256M"
# Unità del mouse QEMU fino al titolo di FILE dall'angolo: 2 unità per punto logico a velocità 3.
RX = int(sys.argv[3]) if len(sys.argv) > 3 else 600
RY = int(sys.argv[4]) if len(sys.argv) > 4 else 200
os.makedirs(OUT, exist_ok=True)
SOCK = os.path.join(ROOT, "build", "qmp-drag.sock")
DISK = os.path.join(ROOT, "build", "drag.img")
SERIAL = os.path.join(ROOT, "build", f"serial-drag-{MEM}.log")
subprocess.run(["cp", os.path.join(ROOT, "build", "haikuos.img"), DISK], check=True)
if os.path.exists(SOCK):
    os.remove(SOCK)
qemu = subprocess.Popen(["qemu-system-x86_64", "-drive", f"file={DISK},format=raw,if=ide,index=0,media=disk",
                         "-m", MEM, "-display", "none", "-device", "VGA,vgamem_mb=64", "-no-reboot",
                         "-serial", f"file:{SERIAL}", "-qmp", f"unix:{SOCK},server,nowait"])
time.sleep(3)
s = socket.socket(socket.AF_UNIX)
for _ in range(50):
    try:
        s.connect(SOCK); break
    except OSError:
        time.sleep(0.2)
rd = s.makefile("r")
rd.readline()

def cmd(name, **args):
    s.sendall((json.dumps({"execute": name, "arguments": args}) + "\n").encode())
    while True:
        r = json.loads(rd.readline())
        if "return" in r or "error" in r:
            return r

def key(*q):
    cmd("send-key", keys=[{"type": "qcode", "data": x} for x in q])
    time.sleep(0.3)

def rel(dx, dy, step=20, pause=0.08):
    while dx or dy:
        sx = max(-step, min(step, dx)); sy = max(-step, min(step, dy))
        ev = []
        if sx: ev.append({"type": "rel", "data": {"axis": "x", "value": sx}})
        if sy: ev.append({"type": "rel", "data": {"axis": "y", "value": sy}})
        cmd("input-send-event", events=ev)
        time.sleep(pause)
        dx -= sx; dy -= sy
    time.sleep(0.5)

def button(down):
    cmd("input-send-event", events=[{"type": "btn", "data": {"button": "left", "down": down}}])
    time.sleep(0.4)

def shot(name):
    time.sleep(1.0)
    ppm = os.path.join(ROOT, "build", "shot-drag.ppm")
    cmd("screendump", filename=ppm)
    time.sleep(0.5)
    im = Image.open(ppm)
    im.resize((im.size[0] // 3, im.size[1] // 3), Image.LANCZOS).save(os.path.join(OUT, name))
    print("salvato", os.path.join(OUT, name))

cmd("qmp_capabilities")
time.sleep(2)
key("meta_l"); [key(c) for c in "file"]; key("ret")   # FILE, centrata
time.sleep(1)
# Movimento relativo non lineare in QEMU: prima nell'angolo in alto a sinistra (bloccato a 0,0),
# poi solo in avanti a piccoli passi fino al titolo della finestra.
rel(-3000, -3000, step=40, pause=0.03)
rel(RX, RY, step=5, pause=0.06)
shot(f"drag_{MEM}_prima.png")
button(True)
rel(400, 120, step=5, pause=0.12)                  # trascinamento
button(False)
shot(f"drag_{MEM}.png")
time.sleep(1.5)
qemu.terminate(); qemu.wait()
for line in open(SERIAL, errors="replace"):
    if "compositore" in line:
        print(line.strip())
lines = [l.strip() for l in open(SERIAL, errors="replace") if l.startswith("[budget]")]
for l in lines[-2:]:
    print(l)
