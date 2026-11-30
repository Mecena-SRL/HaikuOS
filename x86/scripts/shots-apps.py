#!/usr/bin/env python3
# Screenshot delle app di sistema (FILE, TERMINALE, IMPOSTAZIONI) in QEMU headless.
# Uso: shots-apps.py <cartella_output> [scala]. Richiede build/haikuos.img e Pillow.
# `scala` (default 2) riduce i PNG salvati (lo schermo QEMU può essere 3840x2160).
import json, os, socket, subprocess, sys, time
from PIL import Image

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))  # x86/
OUT = sys.argv[1] if len(sys.argv) > 1 else os.path.join(ROOT, "build", "shots")
DOWN = int(sys.argv[2]) if len(sys.argv) > 2 else 2
os.makedirs(OUT, exist_ok=True)
SOCK = os.path.join(ROOT, "build", "qmp-apps.sock")
if os.path.exists(SOCK):
    os.remove(SOCK)
DISK = os.path.join(ROOT, "build", "apps.img")
subprocess.run(["cp", os.path.join(ROOT, "build", "haikuos.img"), DISK], check=True)

qemu = subprocess.Popen(["qemu-system-x86_64", "-drive", f"file={DISK},format=raw,if=ide,index=0,media=disk",
                         "-m", "256M", "-display", "none", "-device", "VGA,vgamem_mb=64", "-no-reboot",
                         "-serial", f"file:{ROOT}/build/serial-apps.log", "-qmp", f"unix:{SOCK},server,nowait"])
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

def key(*qcodes, wait=0.25):
    cmd("send-key", keys=[{"type": "qcode", "data": q} for q in qcodes])
    time.sleep(wait)

QC = {" ": "spc", "/": "slash", ".": "dot", "-": "minus", "\t": "tab", "\n": "ret", "=": "equal", ",": "comma"}

def type_text(text):
    for ch in text:
        if ch.isupper():
            key("shift", ch.lower())
        elif ch == "_":
            key("shift", "minus")
        else:
            key(QC.get(ch, ch))

def shot(name):
    time.sleep(1.0)
    ppm = os.path.join(ROOT, "build", "shot-apps.ppm")
    cmd("screendump", filename=ppm)
    time.sleep(0.5)
    im = Image.open(ppm)
    if DOWN > 1:
        im = im.resize((im.size[0] // DOWN, im.size[1] // DOWN), Image.LANCZOS)
    im.save(os.path.join(OUT, name))
    print("salvato", os.path.join(OUT, name))

def open_app(query):
    key("meta_l")
    type_text(query)
    key("ret", wait=0.5)

cmd("qmp_capabilities")
time.sleep(2)
open_app("term")
type_text("ls\n")
type_text("cd doc\t\n")
type_text("cd ..\n")
type_text("mkdir prova\n")
type_text("cp note.txt prova\n")
type_text("ls prova\n")
type_text("cat \t")
shot("term_01.png")
key("f4")
open_app("file")
shot("file_01_lista.png")
key("down"); key("down"); key("down"); key("down")   # note.txt
key("ctrl", "c")
key("home"); key("ret")                             # documenti
key("ctrl", "v")
key("backspace")
key("ctrl", "g")                                    # griglia
shot("file_02_griglia.png")
key("ctrl", "g")
key("ctrl", "n"); type_text("-progetti")           # nuova cartella in rinomina
shot("file_03_rinomina.png")
key("ret")
key("spc"); key("spc")
key("delete")
shot("file_04_conferma.png")
key("esc")
qemu.terminate(); qemu.wait()
