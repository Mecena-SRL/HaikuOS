#!/usr/bin/env bash
# Schermo a tocco USB in QEMU (docs/peripheral-classes.md, §10): uno finto (`usb-tocco-finto.py`) collegato a
# macchina accesa, coi gesti di una persona: due colpetti su un'icona, un dito che trascina il foglio, due dita
# che scorrono, un dito fermo, lo schermo staccato a metà. Poi il puntatore assoluto di QEMU (`usb-tablet`).
# Usa build/haikuos.img (scripts/build.sh). Requisiti: qemu-system-x86_64 con usb-redir, python3 con PIL.
# Schermate in build/tocco.
set -uo pipefail
cd "$(dirname "$0")/.."
[ -f build/haikuos.img ] || bash scripts/build.sh >/dev/null || exit 1
D=build/tocco; rm -rf $D; mkdir -p $D
D=$D python3 - <<'P'
import json, os, socket, subprocess, sys, time
from PIL import Image, ImageChops
D = os.environ["D"]; W, H = 1280, 800
vetro = subprocess.Popen([sys.executable, "scripts/usb-tocco-finto.py", f"{D}/t.sock"], stdin=subprocess.PIPE, stdout=open(f"{D}/vetro.txt", "w"), text=True)
while not os.path.exists(f"{D}/t.sock"): time.sleep(0.1)
q = subprocess.Popen(["timeout", "240", "qemu-system-x86_64", "-snapshot", "-drive", "file=build/haikuos.img,format=raw,if=ide,index=0,media=disk", "-smp", "2", "-m", "768M",
    "-display", "none", "-no-reboot", "-serial", f"file:{D}/log", "-qmp", f"unix:{D}/qmp,server,nowait", "-vga", "none", "-device", f"virtio-gpu-pci,id=vgpu,xres={W},yres={H}",
    "-device", "qemu-xhci,id=xhci", "-chardev", f"socket,id=t,path={D}/t.sock"], stderr=open(f"{D}/qemu.err", "w"))
esito = 0
def ok(nome, si):
    global esito
    print("OK   " if si else "FALLITO", nome, flush=True); esito |= not si
def log(): return open(f"{D}/log", errors="replace").read()
def aspetta(t, volte=1, secondi=100):
    for _ in range(secondi * 5):
        if os.path.exists(f"{D}/log") and log().count(t) >= volte: return True
        time.sleep(0.2)
    return False
try:
    aspetta("[desk] scrivania pronta")
    s = socket.socket(socket.AF_UNIX); s.connect(f"{D}/qmp"); f = s.makefile("rw"); f.readline()
    def cmd(c, a=None):
        f.write(json.dumps({"execute": c, **({"arguments": a} if a else {})}) + "\n"); f.flush()
        while "return" not in (r := json.loads(f.readline())) and "error" not in r: pass
        if "error" in r: print("QMP:", r["error"]["desc"])
    def foto(n):
        cmd("screendump", {"filename": f"{D}/s.ppm", "device": "vgpu"})
        i = Image.open(f"{D}/s.ppm").convert("RGB"); i.save(f"{D}/{n}.png"); return i
    def cambia(a, b, r):
        """Quanta parte del riquadro `r` è cambiata, in percento."""
        d = ImageChops.difference(a.crop(r), b.crop(r)).convert("L").point(lambda v: 255 * (v > 12))
        return d.histogram()[255] * 100 // (d.width * d.height)
    def di(verbo, id, x=None, y=None):
        vetro.stdin.write(f"{verbo} {id}" + (f" {x / W} {y / H}" if x is not None else "") + "\n"); vetro.stdin.flush(); time.sleep(0.05)
    def colpo(x, y): di("giu", 1, x, y); di("su", 1)
    def trascina(ids, x0, y0, x1, y1, passi=10, lascia=True):
        for k, i in enumerate(ids): di("giu", i, x0 + 60 * k, y0)
        for p in range(1, passi + 1):
            for k, i in enumerate(ids): di("muovi", i, x0 + 60 * k + (x1 - x0) * p // passi, y0 + (y1 - y0) * p // passi)
        if lascia:
            for i in ids: di("su", i)
    cmd("qmp_capabilities")
    cmd("send-key", {"keys": [{"type": "qcode", "data": "ret"}]}); aspetta("[ok] accesso"); time.sleep(2)
    cmd("device_add", {"driver": "usb-redir", "id": "ut", "chardev": "t", "bus": "xhci.0"})
    ok("schermo riconosciuto, col suo mouse accanto", aspetta("[ok] schermo a tocco USB: 2 dita per report", secondi=20))
    time.sleep(1); a = foto("1-prima")
    centro = (300, 100, 1000, 650)
    colpo(58, 72); time.sleep(1.2); b = foto("2-un-colpetto")
    ok("un colpetto sceglie e non apre", cambia(a, b, centro) == 0 and cambia(a, b, (10, 40, 110, 130)) > 0)
    colpo(58, 72); colpo(64, 67); time.sleep(4); b = foto("3-aperto")
    ok("due colpetti aprono", cambia(a, b, centro) > 30)
    # Dove sta il foglio: il riquadro di ciò che è cambiato, via la barra e l'Orizzonte.
    box = ImageChops.difference(a.crop((120, 40, W, 720)), b.crop((120, 40, W, 720))).convert("L").point(lambda v: 255 * (v > 90)).getbbox()
    x0, y0, x1 = box[0] + 120, box[1] + 40, box[2] + 120
    print("      foglio da", (x0, y0), "a", x1)
    tx = x0 + 494  # il vuoto fra la casella Cerca e il titolo, che apre un menu suo
    trascina([1], tx, y0 + 12, tx + 120, y0 + 72); time.sleep(1.5); c = foto("4-trascinato")
    ok("un dito trascina il foglio", cambia(b, c, (x0 + 5, y0 + 5, x0 + 105, y0 + 300)) > 60)
    trascina([1, 2, 3], x0 + 300, y0 + 330, x0 + 300, y0 + 180); time.sleep(1.5); e = foto("5-scorso")
    ok("tre dita non premono e non trascinano", cambia(c, e, (0, 40, 110, 700)) == 0 and cambia(c, e, (x1 + 125, 40, W, 700)) == 0)
    ok("e fanno scorrere il testo", cambia(c, e, (x0 + 150, y0 + 100, x0 + 400, y0 + 200)) > 1)
    di("giu", 1, 1150, 600); time.sleep(1.5); g = foto("6-menu"); di("su", 1); time.sleep(0.5); h = foto("7-menu-resta")
    ok("un dito fermo apre il menu, che resta", cambia(e, g, (900, 300, W, 720)) > 3 and cambia(g, h, (900, 300, W, 720)) < 2)
    colpo(1230, 200); time.sleep(1)
    # La tastiera sullo schermo: un colpetto nel testo la apre, i tasti scrivono, il suo tasto la chiude.
    a = foto("7a-prima"); colpo(x0 + 120 + 300, y0 + 60 + 100); time.sleep(1.5); b = foto("7b-tastiera")
    ok("un colpetto nel testo apre la tastiera", cambia(a, b, (0, 480, W, H)) > 15)
    for k in (60, 165, 270): colpo(k, 570)  # q, w, e
    time.sleep(1.2); c = foto("7c-scritto")
    ok("i suoi tasti scrivono nel testo", cambia(b, c, (x0 + 145, 70, x0 + 205, 105)) > 2 and cambia(b, c, (0, 480, W, H)) < 2)
    colpo(1165, 765); time.sleep(1.2); g = foto("7d-chiusa")
    ok("si chiude e il foglio torna al suo posto", cambia(a, g, (0, 480, W, H)) < 2 and cambia(a, g, (x0 + 125, y0 + 60, x1 + 115, y0 + 90)) < 12)
    # Staccato mentre trascina: il foglio non resta appeso al puntatore di dopo.
    trascina([1], tx + 120, y0 + 72, tx + 60, y0 + 72, lascia=False)
    cmd("device_del", {"id": "ut"}); ok("staccato", aspetta("staccato un dispositivo", secondi=20)); time.sleep(1); i = foto("8-staccato")
    cmd("device_add", {"driver": "usb-tablet", "id": "tav", "bus": "xhci.0"})
    ok("puntatore assoluto di QEMU riconosciuto", aspetta("[ok] puntatore assoluto USB", secondi=20)); time.sleep(1)
    def punta(x, y, *tasti):
        ev = [{"type": "abs", "data": {"axis": "x", "value": x * 32767 // W}}, {"type": "abs", "data": {"axis": "y", "value": y * 32767 // H}}]
        cmd("input-send-event", {"events": ev + [{"type": "btn", "data": {"button": "right", "down": g}} for g in tasti]}); time.sleep(0.3)
    punta(1200, 640); time.sleep(0.7); l = foto("9-puntatore")
    ok("il puntatore va dove dice, il foglio resta", cambia(i, l, (1195, 635, 1225, 670)) > 5 and cambia(i, l, (130, 100, 1000, 600)) < 2)
    punta(1150, 600, True); punta(1150, 600, False); time.sleep(1); m = foto("10-destro")
    ok("il suo tasto destro apre il menu", cambia(l, m, (900, 300, W, 720)) > 3)
finally:
    q.terminate(); vetro.kill(); q.wait()
v = open(f"{D}/vetro.txt").read()
ok("messo nel modo a più dita, il resto del report com'era", "modo 2 identificativo 7" in v)
ok("nessun comando vendor", "VENDOR" not in v)
ok("nessun panico", "[PANIC]" not in log())
os.path.exists(f"{D}/s.ppm") and os.unlink(f"{D}/s.ppm")
sys.exit(esito)
P
