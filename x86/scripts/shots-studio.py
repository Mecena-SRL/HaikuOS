#!/usr/bin/env python3
# Prova Haiku Studio in QEMU: F6 apre l'editor, si dipinge una tile, F5 gioca dal cursore,
# Esc apre il menu del gioco, F4 torna all'editor, F6 chiude. Salva PNG e controlla la seriale.
# Uso: shots-studio.py <cartella_output>. Richiede build/haikuos.img e Pillow.
import json, os, socket, subprocess, sys, time
from PIL import Image

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))  # x86/
OUT = sys.argv[1] if len(sys.argv) > 1 else os.path.join(ROOT, "build")
os.makedirs(OUT, exist_ok=True)
SOCK = os.path.join(ROOT, "build", "qmp-studio.sock")
LOG = os.path.join(ROOT, "build", "serial-studio.log")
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
    ppm = os.path.join(ROOT, "build", "studio.ppm")
    cmd("screendump", filename=ppm)
    time.sleep(0.5)
    img = Image.open(ppm)
    img.save(os.path.join(OUT, name))
    shots.append(img)
    print("salvato", os.path.join(OUT, name), img.size)

cmd("qmp_capabilities")
time.sleep(2)
shot("studio_00_desktop.png")
key("f6", wait=5)
shot("studio_01_mondo.png")
key("f2", wait=4)
for _ in range(2):
    key("right", wait=1.5)
key("spc", wait=3)
shot("studio_02_mappa.png")
key("f5", wait=8)                      # gioca dal cursore
shot("studio_03_gioco.png")
for k in ("down", "down", "right", "right"):
    key(k, wait=2)
shot("studio_04_cammina.png")
key("esc", wait=4)                     # menu del gioco
shot("studio_05_menu.png")
key("esc", wait=3)
key("f4", wait=5)                      # torna all'editor
shot("studio_06_editor.png")
key("f6", wait=5)                      # chiude lo studio
shot("studio_07_desktop.png")
qemu.terminate()
log = open(LOG, errors="replace").read()
print(log[-1500:])
bad = [l for l in log.splitlines() if "panic" in l.lower() or "errore" in l.lower() or "eccezione" in l.lower()]
print("righe sospette:", bad)
sys.exit(1 if bad else 0)
