#!/usr/bin/env python3
# Scacchi in QEMU headless: apre SCACCHI dal menu, gioca 1. e4 da tastiera, aspetta la risposta
# del motore, chiede un consiglio e salva gli screenshot. Verifica la seriale.
# Uso: shots-chess.py <cartella_output>. Richiede build/haikuos.img e Pillow.
import json, os, socket, subprocess, sys, time
from PIL import Image

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))  # x86/
OUT = sys.argv[1] if len(sys.argv) > 1 else os.path.join(ROOT, "build", "shots")
os.makedirs(OUT, exist_ok=True)
SOCK = os.path.join(ROOT, "build", "qmp-chess.sock")
DISK = os.path.join(ROOT, "build", "chess.img")
SERIAL = os.path.join(ROOT, "build", "serial-chess.log")
subprocess.run(["cp", os.path.join(ROOT, "build", "haikuos.img"), DISK], check=True)
if os.path.exists(SOCK):
    os.remove(SOCK)
p = subprocess.Popen(["qemu-system-x86_64", "-drive", f"file={DISK},format=raw,if=ide,index=0,media=disk",
                      "-m", "256M", "-display", "none", "-device", "VGA,vgamem_mb=64", "-no-reboot",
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


def key(*q, wait=0.3):
    cmd("send-key", keys=[{"type": "qcode", "data": k} for k in q])
    time.sleep(wait)


def shot(name, wait=1.5):
    time.sleep(wait)
    ppm = os.path.join(ROOT, "build", "shot-chess.ppm")
    cmd("screendump", filename=ppm)
    time.sleep(0.5)
    Image.open(ppm).save(os.path.join(OUT, name))
    print("salvato", os.path.join(OUT, name))


cmd("qmp_capabilities")
time.sleep(2)
key("meta_l")
for ch in "scacchi":
    key(ch, wait=0.15)
key("ret", wait=1.0)
shot("chess-qemu-start.png", wait=8.0)
# 1. e4 col cursore (parte da e2): Invio, su, su, Invio.
for k in ("ret", "up", "up", "ret"):
    key(k)
shot("chess-qemu-e4.png", wait=25.0)
key("h", wait=0.5)
shot("chess-qemu-hint.png", wait=20.0)
p.terminate()
p.wait()
log = open(SERIAL, errors="replace").read()
ok = "[ok] scacchi aperti" in log and "PANIC" not in log
print("seriale:", "OK" if ok else "FALLITO")
print("\n".join(l for l in log.splitlines() if "scacchi" in l or "PANIC" in l))
sys.exit(0 if ok else 1)
