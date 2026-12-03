#!/usr/bin/env python3
# Screenshot delle app di sistema (TERMINALE, FILE, IMPOSTAZIONI) in QEMU headless,
# poi un secondo avvio sullo stesso disco per vedere le impostazioni salvate.
# Uso: shots-apps.py <cartella_output> [riduzione]. Richiede build/haikuos.img e Pillow.
# `riduzione` (default 2) divide la misura dei PNG (lo schermo QEMU può essere 3840x2160).
import json, os, socket, subprocess, sys, time
from PIL import Image

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))  # x86/
OUT = sys.argv[1] if len(sys.argv) > 1 else os.path.join(ROOT, "build", "shots")
DOWN = int(sys.argv[2]) if len(sys.argv) > 2 else 2
os.makedirs(OUT, exist_ok=True)
SOCK = os.path.join(ROOT, "build", "qmp-apps.sock")
DISK = os.path.join(ROOT, "build", "apps.img")
SERIAL = os.path.join(ROOT, "build", "serial-apps.log")
subprocess.run(["cp", os.path.join(ROOT, "build", "haikuos.img"), DISK], check=True)
QC = {" ": "spc", "/": "slash", ".": "dot", "-": "minus", "\t": "tab", "\n": "ret", "=": "equal", ",": "comma"}


class Vm:
    def __init__(self, serial):
        if os.path.exists(SOCK):
            os.remove(SOCK)
        self.p = subprocess.Popen(["qemu-system-x86_64", "-drive", f"file={DISK},format=raw,if=ide,index=0,media=disk",
                                   "-m", "256M", "-display", "none", "-device", "VGA,vgamem_mb=64", "-no-reboot",
                                   "-serial", f"file:{serial}", "-qmp", f"unix:{SOCK},server,nowait"])
        time.sleep(3)
        self.s = socket.socket(socket.AF_UNIX)
        for _ in range(50):
            try:
                self.s.connect(SOCK); break
            except OSError:
                time.sleep(0.2)
        self.rd = self.s.makefile("r")
        self.rd.readline()
        self.cmd("qmp_capabilities")
        time.sleep(2)

    def cmd(self, name, **args):
        self.s.sendall((json.dumps({"execute": name, "arguments": args}) + "\n").encode())
        while True:
            r = json.loads(self.rd.readline())
            if "return" in r or "error" in r:
                return r

    def key(self, *qcodes, wait=0.25):
        self.cmd("send-key", keys=[{"type": "qcode", "data": q} for q in qcodes])
        time.sleep(wait)

    def type(self, text):
        for ch in text:
            if ch.isupper():
                self.key("shift", ch.lower())
            elif ch == "_":
                self.key("shift", "minus")
            else:
                self.key(QC.get(ch, ch))

    def shot(self, name):
        time.sleep(1.0)
        ppm = os.path.join(ROOT, "build", "shot-apps.ppm")
        self.cmd("screendump", filename=ppm)
        time.sleep(0.5)
        im = Image.open(ppm)
        if DOWN > 1:
            im = im.resize((im.size[0] // DOWN, im.size[1] // DOWN), Image.LANCZOS)
        im.save(os.path.join(OUT, name))
        print("salvato", os.path.join(OUT, name))

    def open_app(self, query):
        self.key("meta_l")
        self.type(query)
        self.key("ret", wait=0.5)

    def quit(self):
        self.p.terminate()
        self.p.wait()


vm = Vm(SERIAL)
vm.open_app("term")
vm.type("ls\n")
vm.type("cd doc\t\n")
vm.type("cd ..\n")
vm.type("mkdir prova\n")
vm.type("cp note.txt prova\n")
vm.type("ls prova\n")
vm.type("cat \t")
vm.shot("term_01.png")
vm.key("f4")

vm.open_app("file")
vm.shot("file_01_lista.png")
for _ in range(5):
    vm.key("down")                       # note.txt
vm.key("ctrl", "c")
vm.key("home"); vm.key("ret")            # documenti
vm.key("ctrl", "v")
vm.key("backspace")
vm.key("ctrl", "g")                      # griglia
vm.shot("file_02_griglia.png")
vm.key("ctrl", "g")
vm.key("ctrl", "n"); vm.type("-progetti")  # nuova cartella in rinomina
vm.shot("file_03_rinomina.png")
vm.key("ret")
vm.key("spc"); vm.key("spc")
vm.key("delete")
vm.shot("file_04_conferma.png")
vm.key("esc")
vm.key("f10")                            # menu dell'app
vm.key("down"); vm.key("down")
vm.shot("file_05_menu.png")
vm.key("esc")
vm.key("ctrl", "w")                      # chiude la finestra

vm.open_app("impost")
vm.shot("set_01_schermo.png")
vm.key("down"); vm.key("down")           # Fuso orario
vm.key("ret")
for _ in range(7):
    vm.key("down")                       # Asia/Tokyo
vm.key("ret")
vm.key("esc"); vm.key("down"); vm.key("down")   # Tema
vm.key("ret"); vm.key("down"); vm.key("ret")    # VERDE
vm.shot("set_02_tema.png")
vm.key("ctrl", "s")
vm.shot("set_03_salvato.png")
vm.quit()

# Secondo avvio sullo stesso disco: tema, fuso e contatore di avvii devono restare.
vm = Vm(SERIAL + ".2")
vm.open_app("impost")
for _ in range(5):
    vm.key("down")                       # Sistema
vm.shot("set_04_dopo_riavvio.png")
vm.quit()
for log in (SERIAL, SERIAL + ".2"):
    for line in open(log, errors="replace"):
        if "storage" in line or "impostazioni" in line:
            print(os.path.basename(log), line.strip())
