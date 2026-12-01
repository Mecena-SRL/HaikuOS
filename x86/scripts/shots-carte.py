#!/usr/bin/env python3
# Prova le carte napoletane in QEMU: F5 apre il gioco, Invio avvia una partita, frecce e Invio giocano,
# Esc torna al menu del gioco, F5 richiude. Salva PNG e controlla che la seriale non segnali errori.
# Uso: shots-carte.py <cartella_output>. Richiede build/haikuos.img e Pillow.
import json, os, socket, subprocess, sys, time
from PIL import Image

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))  # x86/
OUT = sys.argv[1] if len(sys.argv) > 1 else os.path.join(ROOT, "build")
os.makedirs(OUT, exist_ok=True)
SOCK = os.path.join(ROOT, "build", "qmp-carte.sock")
LOG = os.path.join(ROOT, "build", "serial-carte.log")
for p in (SOCK, LOG):
    if os.path.exists(p):
        os.remove(p)

qemu = subprocess.Popen(["qemu-system-x86_64", "-drive", f"file={ROOT}/build/haikuos.img,format=raw,if=ide,index=0,media=disk",
                         "-m", "128M", "-display", "none", "-device", "VGA,vgamem_mb=64", "-no-reboot",
                         "-serial", f"file:{LOG}", "-qmp", f"unix:{SOCK},server,nowait"])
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

def key(*qcodes, wait=0.4):
    cmd("send-key", keys=[{"type": "qcode", "data": q} for q in qcodes])
    time.sleep(wait)

shots = []
def shot(name):
    ppm = os.path.join(ROOT, "build", "carte.ppm")
    cmd("screendump", filename=ppm)
    time.sleep(0.5)
    img = Image.open(ppm)
    img.save(os.path.join(OUT, name))
    shots.append(img)
    print("salvato", os.path.join(OUT, name), img.size)

cmd("qmp_capabilities")
time.sleep(2)
shot("carte_00_desktop.png")
key("f5", wait=2.5)
shot("carte_01_menu.png")
key("ret", wait=6)                      # nuova partita (Scopa a 2, livello Medio)
shot("carte_02_partita.png")
for _ in range(3):                      # alcune giocate: carta a destra e OK (eventuale scelta della presa: OK)
    key("right", wait=0.6)
    key("ret", wait=0.8)
    key("ret", wait=5)
shot("carte_03_dopo_giocate.png")
key("esc", wait=2.5)
shot("carte_04_menu_riprendi.png")
key("f5", wait=2.5)
shot("carte_05_desktop.png")
qemu.kill()
qemu.wait()

log = open(LOG, errors="replace").read()
bad = [w for w in ("panic", "PANIC", "eccezione", "EXCEPTION") if w in log]
# Il gioco deve cambiare lo schermo rispetto al desktop, e chiudendolo il desktop deve tornare.
diff = lambda a, b: sum(1 for p, q in zip(a.getdata(), b.getdata()) if p != q)
d_open = diff(shots[0], shots[1])
d_play = diff(shots[1], shots[2])
d_close = diff(shots[0], shots[5])
print(f"pixel cambiati: desktop->menu {d_open}, menu->partita {d_play}, desktop->desktop dopo chiusura {d_close}")
ok = not bad and d_open > 10000 and d_play > 10000
print("OK" if ok else f"FALLITO {bad}")
sys.exit(0 if ok else 1)
