#!/usr/bin/env python3
# Avvia HaikuOS in QEMU (512 MB: heap grande, scrivania configurata) e salva schermate PNG.
# Uso: shots-desk.py <cartella> [larghezza altezza]. Richiede build/haikuos.img e Pillow.
import json, os, socket, subprocess, sys, time
from PIL import Image

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
OUT = sys.argv[1] if len(sys.argv) > 1 else os.path.join(ROOT, "build")
os.makedirs(OUT, exist_ok=True)
SOCK = os.path.join(ROOT, "build", "qmp-desk.sock")
if os.path.exists(SOCK):
    os.remove(SOCK)
args = ["qemu-system-x86_64", "-drive", f"file={ROOT}/build/haikuos.img,format=raw,if=ide,index=0,media=disk",
        "-m", "512M", "-display", "none", "-device", "VGA,vgamem_mb=16", "-no-reboot",
        "-serial", f"file:{ROOT}/build/serial-desk.log", "-qmp", f"unix:{SOCK},server,nowait"]
if os.path.exists("/dev/kvm"):
    args += ["-enable-kvm"]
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
    ppm = os.path.join(ROOT, "build", "desk.ppm")
    cmd("screendump", filename=ppm)
    time.sleep(0.5)
    Image.open(ppm).save(os.path.join(OUT, name + ".png"))
    print("salvata", name)

def wait_serial(word, t=240):
    log = os.path.join(ROOT, "build", "serial-desk.log")
    end = time.time() + t
    while time.time() < end:
        if os.path.exists(log) and word in open(log, errors="replace").read():
            return True
        time.sleep(1)
    return False

ok = wait_serial("scrivania configurata")
time.sleep(25)
shot("qemu_01_accesso")
key("ret", wait=25)
shot("qemu_02_scrivania")
key("meta_l", "spc", wait=10)
text("monolite")
time.sleep(20)
shot("qemu_03_spotlight_contenuti")
key("ret", wait=40)
shot("qemu_04_testo")
key("meta_l", "shift", "3", wait=40)
shot("qemu_05_istantanea")
key("f4", wait=30)
shot("qemu_06_launchpad")
key("esc", wait=20)
key("meta_l", wait=30)
shot("qemu_07_mission_control")
key("esc", wait=20)
cmd("quit")
qemu.wait()
print("seriale ok" if ok else "seriale: scrivania non avviata")
