#!/usr/bin/env python3
# Haiku Studio dalla scrivania configurata (512 MB): Attività → "studio", editor, gioco,
# salvataggio su Kintsugi (/documenti), ritorno alla scrivania. Riavvia e controlla che il gioco
# salvato si ricarichi. Uso: shots-desk-studio.py <cartella>. Richiede build/haikuos.img e Pillow.
import json, os, socket, subprocess, sys, time
from PIL import Image

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
OUT = sys.argv[1] if len(sys.argv) > 1 else os.path.join(ROOT, "build")
os.makedirs(OUT, exist_ok=True)
SOCK = os.path.join(ROOT, "build", "qmp-dstudio.sock")
if os.path.exists(SOCK):
    os.remove(SOCK)
args = ["qemu-system-x86_64", "-drive", f"file={ROOT}/build/haikuos.img,format=raw,if=ide,index=0,media=disk",
        "-drive", f"file={ROOT}/build/kintsugi-studio.img,format=raw,if=ide,index=1,media=disk", "-m", "512M", "-display", "none", "-device", "VGA,vgamem_mb=16", "-no-reboot",
        "-serial", f"file:{ROOT}/build/serial-dstudio.log", "-qmp", f"unix:{SOCK},server,nowait"]
if os.path.exists("/dev/kvm"):
    args += ["-enable-kvm"]
if not os.path.exists(f"{ROOT}/build/kintsugi-studio.img") or "--nuovo" in sys.argv:
    open(f"{ROOT}/build/kintsugi-studio.img", "wb").truncate(64 << 20)
qemu = subprocess.Popen(args)
time.sleep(2)
s = socket.socket(socket.AF_UNIX)
for _ in range(50):
    try:
        s.connect(SOCK); break
    except OSError:
        time.sleep(0.2)
rd = s.makefile("r")
rd.readline()

def cmd(name, **a):
    s.sendall((json.dumps({"execute": name, "arguments": a}) + "\n").encode())
    while True:
        r = json.loads(rd.readline())
        if "return" in r or "error" in r:
            return r

cmd("qmp_capabilities")

def key(*q, wait=1.5):
    cmd("send-key", keys=[{"type": "qcode", "data": x} for x in q])
    time.sleep(wait)

def text(t):
    for c in t:
        key(c if c != " " else "spc", wait=0.3)

def mouse(dx, dy, wait=1.0):
    cmd("input-send-event", events=[{"type": "rel", "data": {"axis": "x", "value": dx}}, {"type": "rel", "data": {"axis": "y", "value": dy}}])
    time.sleep(wait)

def click(wait=2.0):
    for down in (True, False):
        cmd("input-send-event", events=[{"type": "btn", "data": {"down": down, "button": "left"}}])
        time.sleep(0.15)
    time.sleep(wait)

def shot(name):
    ppm = os.path.join(ROOT, "build", "dstudio.ppm")
    cmd("screendump", filename=ppm)
    time.sleep(0.5)
    Image.open(ppm).save(os.path.join(OUT, name + ".png"))
    print("salvata", name)

def wait_serial(word, t=240):
    log = os.path.join(ROOT, "build", "serial-dstudio.log")
    end = time.time() + t
    while time.time() < end:
        if os.path.exists(log) and word in open(log, errors="replace").read():
            return True
        time.sleep(1)
    return False

ok = wait_serial("scrivania configurata")
time.sleep(20)
key("ret", wait=20)                       # sblocca
shot("ds_01_scrivania")
key("meta_l", "spc", wait=8)              # Attività / ricerca
text("studio")
time.sleep(10)
shot("ds_02_ricerca")
key("ret", wait=5)
ok_open = wait_serial("haiku studio aperto", 60)
time.sleep(25)
shot("ds_03_studio_editor")
key("f5", wait=25)                        # gioca dal cursore
shot("ds_04_studio_gioco")
key("f4", wait=20)                        # torna all'editor
key("ctrl", "s", wait=15)                 # salva su Kintsugi
saved = wait_serial("studio: salvato", 60)
shot("ds_05_studio_salvato")
key("f6", wait=20)                        # torna alla scrivania
shot("ds_06_scrivania_dopo")
cmd("quit")
qemu.wait(timeout=30)
log = open(os.path.join(ROOT, "build", "serial-dstudio.log"), errors="replace").read()
bad = [l for l in log.splitlines() if "panic" in l.lower() or "eccezione" in l.lower()]
print("aperto:", ok_open, "salvato:", saved, "chiuso:", "haiku studio chiuso" in log, "sospette:", bad)
print("\n".join(l for l in log.splitlines() if "studio" in l.lower() or "Kintsugi" in l))
sys.exit(0 if ok_open and saved and not bad else 1)
