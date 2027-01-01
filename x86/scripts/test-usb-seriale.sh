#!/usr/bin/env bash
# Porte seriali USB e ricevitori senza protocollo boot in QEMU (docs/atomic-protocols.md, §8): i comandi
# `seriale` del Terminale si scrivono con una tastiera a soli report (`usb-tocco-finto.py tasti`), verso una
# scheda CDC-ACM finta e una con un CH340 (`usb-seriale-finta.py`), e l'adattatore FTDI di QEMU (`usb-serial`).
# Usa build/haikuos.img (scripts/build.sh). Requisiti: qemu-system-x86_64 con usb-redir, python3 con PIL.
set -uo pipefail
cd "$(dirname "$0")/.."
[ -f build/haikuos.img ] || bash scripts/build.sh >/dev/null || exit 1
D=build/seriale; rm -rf $D; mkdir -p $D
D=$D python3 - <<'P'
import hashlib, json, os, socket, struct, subprocess, sys, threading, time
from PIL import Image, ImageChops
D = os.environ["D"]; W, H = 1280, 800
tasti = subprocess.Popen([sys.executable, "scripts/usb-tocco-finto.py", f"{D}/t.sock", "tasti"], stdin=subprocess.PIPE, stdout=open(f"{D}/tasti.txt", "w"), text=True)
scheda = subprocess.Popen([sys.executable, "scripts/usb-seriale-finta.py", f"{D}/s.sock"], stdout=open(f"{D}/scheda.txt", "w"))
scheda2 = subprocess.Popen([sys.executable, "scripts/usb-seriale-finta.py", f"{D}/c.sock", "ch340"], stdout=open(f"{D}/ch340.txt", "w"))
srv = socket.socket(socket.AF_UNIX); srv.bind(f"{D}/f.sock"); srv.listen(1)
while not (os.path.exists(f"{D}/t.sock") and os.path.exists(f"{D}/s.sock") and os.path.exists(f"{D}/c.sock")): time.sleep(0.1)
q = subprocess.Popen(["timeout", "200", "qemu-system-x86_64", "-snapshot", "-drive", "file=build/haikuos.img,format=raw,if=ide,index=0,media=disk", "-smp", "2", "-m", "768M",
    "-display", "none", "-no-reboot", "-serial", f"file:{D}/log", "-qmp", f"unix:{D}/qmp,server,nowait", "-vga", "none", "-device", f"virtio-gpu-pci,id=vgpu,xres={W},yres={H}",
    "-device", "qemu-xhci,id=xhci,p2=8", "-chardev", f"socket,id=t,path={D}/t.sock", "-chardev", f"socket,id=s,path={D}/s.sock", "-chardev", f"socket,id=f,path={D}/f.sock", "-chardev", f"socket,id=c,path={D}/c.sock"], stderr=open(f"{D}/qemu.err", "w"))
esito = 0
def ok(nome, si):
    global esito
    print("OK   " if si else "FALLITO", nome, flush=True); esito |= not si
leggi = lambda f: open(f"{D}/{f}", errors="replace").read() if os.path.exists(f"{D}/{f}") else ""
def aspetta(f, t, secondi=20):
    for _ in range(secondi * 5):
        if t in (leggi(f) if isinstance(f, str) else f().decode(errors="replace")): return True
        time.sleep(0.2)
    print("      mai visto:", t); return False
ftdi = bytearray()
def filo():  # il capo lontano dell'FTDI: rimanda ogni riga con «eco »
    global io; io = srv.accept()[0]
    while b := io.recv(4096):
        ftdi.extend(b)
        if ftdi.endswith(b"\n"): io.sendall(b"eco " + ftdi.splitlines()[-1] + b"\r\n")
threading.Thread(target=filo, daemon=True).start()
def manda(r): tasti.stdin.write(r.hex() + "\n"); tasti.stdin.flush(); time.sleep(0.03)
def premi(u, mod=0):
    m = bytearray(15); m[u >> 3] |= 1 << (u & 7)
    manda(bytes([1, mod]) + bytes(m)); manda(bytes([1]) + bytes(16))
# Tastiera italiana: carattere, tasto, Maiusc.
IT = {" ": (0x2C, 0), "-": (0x38, 0), "$": (0x21, 2), "(": (0x25, 2), ")": (0x26, 2), "|": (0x35, 2)}
def scrivi(t):
    for c in t:
        if c.isalpha(): premi(4 + ord(c) - 97)
        elif c.isdigit(): premi(0x1E + (int(c) - 1) % 10)
        else: premi(*IT[c])
    premi(0x28)
try:
    aspetta("log", "[desk] scrivania pronta", 100)
    s = socket.socket(socket.AF_UNIX); s.connect(f"{D}/qmp"); f = s.makefile("rw"); f.readline()
    def cmd(c, a=None):
        f.write(json.dumps({"execute": c, **({"arguments": a} if a else {})}) + "\n"); f.flush()
        while "return" not in (r := json.loads(f.readline())) and "error" not in r: pass
        if "error" in r: print("QMP:", r["error"]["desc"])
    def foto(n):
        cmd("screendump", {"filename": f"{D}/s.ppm", "device": "vgpu"})
        i = Image.open(f"{D}/s.ppm").convert("RGB"); i.save(f"{D}/{n}.png"); return i
    cmd("qmp_capabilities")
    cmd("device_add", {"driver": "usb-redir", "id": "ut", "chardev": "t", "bus": "xhci.0"})
    ok("ricevitore senza protocollo boot riconosciuto", aspetta("log", "[ok] mouse o tastiera USB senza protocollo boot"))
    premi(0x28); ok("la sua tastiera fa entrare", aspetta("log", "[ok] accesso")); time.sleep(1)
    a = foto("1-prima")
    for _ in range(4): manda(bytes([2, 0]) + struct.pack("<hhb", 200, 100, 0))
    time.sleep(0.6); b = foto("2-mouse")
    ok("il suo mouse muove il puntatore", ImageChops.difference(a, b).getbbox() is not None)
    premi(0, 8); time.sleep(0.6); [premi(4 + ord(c) - 97) for c in "terminale"]; time.sleep(0.5); premi(0x28); time.sleep(4)
    cmd("device_add", {"driver": "usb-redir", "id": "us", "chardev": "s", "bus": "xhci.0"})
    ok("scheda CDC-ACM riconosciuta", aspetta("log", '[ok] seriale usb1 "Scheda di prova" (Acm)'))
    cmd("device_add", {"driver": "usb-serial", "id": "uf", "chardev": "f", "bus": "xhci.0", "always-plugged": True})
    ok("adattatore FTDI riconosciuto", aspetta("log", "[ok] seriale usb2") and "(Ftdi)" in leggi("log"))
    time.sleep(1); ok("collegarla non le dice niente", leggi("scheda.txt") == "")
    scrivi("seriale scrivi usb1 presto"); time.sleep(0.5)
    scrivi("seriale apri usb1 9600")
    ok("aperta alla velocità chiesta", aspetta("scheda.txt", "DTR 1") and "velocità 9600 0 0 8" in leggi("scheda.txt") and "presto" not in leggi("scheda.txt"))
    scrivi("seriale scrivi usb1 ciao scheda"); ok("la riga arriva", aspetta("scheda.txt", "riga ciao scheda"))
    time.sleep(0.5); scrivi("seriale apri usb2"); time.sleep(0.5); scrivi("seriale scrivi usb2 prova uno")
    ok("FTDI: la riga arriva", aspetta(lambda: bytes(ftdi), "prova uno\r\n")); time.sleep(0.5)
    scrivi("seriale leggi usb2"); time.sleep(0.5); scrivi("seriale"); time.sleep(1); foto("3-comandi")
    # Quel che si legge da una porta torna fuori dall'altra: così si vede che è arrivato tutto.
    scrivi("seriale scrivi usb2 $(seriale leggi usb1)"); ok("la risposta della scheda si legge", aspetta(lambda: bytes(ftdi), "CIAO SCHEDA"))
    ok("e anche il saluto fatto appena aperta", b"pronta" in ftdi)
    scrivi("seriale scrivi usb1 tanto"); aspetta("scheda.txt", "riga tanto"); time.sleep(1.5)
    scrivi("seriale scrivi usb2 $(seriale leggi usb1 | sha256sum)")
    ok("20000 byte di fila, nessuno perso", aspetta(lambda: bytes(ftdi), hashlib.sha256(b"0123456789" * 2000 + b"\r\n").hexdigest()))
    scrivi("seriale scrivi usb1 sordo"); aspetta("scheda.txt", "riga sordo"); scrivi("seriale scrivi usb1 persa"); time.sleep(0.5)
    scrivi("seriale scrivi usb1 persa || seriale scrivi usb2 rotta"); ok("una porta che rifiuta lo dice", aspetta(lambda: bytes(ftdi), "rotta")); foto("4-sorda")
    scrivi("seriale chiudi usb1"); ok("chiusa: DTR giù", aspetta("scheda.txt", "DTR 0"))
    cmd("device_del", {"id": "uf"}); ok("staccata", aspetta("log", "staccato un dispositivo")); time.sleep(0.5)
    scrivi("seriale scrivi usb2 niente"); scrivi("seriale"); time.sleep(1); foto("5-staccata")
    cmd("device_add", {"driver": "usb-redir", "id": "uc", "chardev": "c", "bus": "xhci.0"})
    ok("CH340 riconosciuto", aspetta("log", '[ok] seriale usb3 "Scheda di prova" (Ch34x)')); time.sleep(1)
    ok("CH340: collegarlo non gli dice niente", leggi("ch340.txt") == "")
    scrivi("seriale apri usb3 9600"); ok("CH340: aperto a 9600 8N1", aspetta("ch340.txt", "DTR 1") and "ch340 a1 c39c b282" in leggi("ch340.txt"))
    scrivi("seriale scrivi usb3 prima riga"); ok("CH340: la riga arriva", aspetta("ch340.txt", "riga prima riga")); time.sleep(0.5)
    scrivi("seriale scrivi usb3 $(seriale leggi usb3)"); ok("CH340: la risposta si legge", aspetta("ch340.txt", "PRIMA RIGA"))
    scrivi("seriale chiudi usb3"); ok("CH340: chiuso, DTR giù", aspetta("ch340.txt", "DTR 0"))
    ok("niente panico", not any(x in leggi("log") for x in ("PANIC", "ECCEZIONE")))
finally:
    q.terminate(); tasti.kill(); scheda.kill(); scheda2.kill(); q.wait()
sys.exit(esito)
P
