#!/usr/bin/env bash
# Scrivania in caratteri sulla seriale (docs/forme.md, forma Terminale). Niente schermo grafico
# (-vga none, nessuna virtio-gpu): tasti e schermo passano dalla seriale. Un emulatore di terminale
# (pyte: pip install pyte) legge quel che è arrivato e ne fa le schermate build/terminale-*.png.
set -uo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"
disk=build/terminale.img
rm -f $disk build/terminale.sock build/terminale.log build/terminale-*.png && truncate -s 64M $disk
timeout 900 qemu-system-x86_64 -snapshot -drive file=build/haikuos.img,format=raw,if=ide,index=0,media=disk \
  -drive file=$disk,format=raw,if=ide,index=1,media=disk,snapshot=off \
  -m 512M -display none -no-reboot -vga none \
  -chardev socket,id=s0,path=build/terminale.sock,server=on,wait=off,logfile=build/terminale.log \
  -serial chardev:s0 >/dev/null 2>&1 &
pid=$!
python3 - <<'P'
import socket, sys, threading, time, pyte
from PIL import Image, ImageDraw, ImageFont
log = "build/terminale.log"
def text(): return open(log, "rb").read() if __import__("os").path.exists(log) else b""
def until(s, t):
    end = time.time() + t
    while s not in text() and time.time() < end: time.sleep(0.2)
    return s in text()
def screen():
    scr = pyte.Screen(80, 24); pyte.ByteStream(scr).feed(text())
    return scr
font = ImageFont.truetype("/usr/share/fonts/truetype/dejavu/DejaVuSansMono.ttf", 24)
def shot(name):
    time.sleep(2)
    scr = screen()
    img = Image.new("RGB", (80 * 16, 24 * 32)); d = ImageDraw.Draw(img)
    col = lambda c, k: "#" + c if len(c) == 6 else k
    for y in range(24):
        for x in range(80):
            c = scr.buffer[y][x]
            d.rectangle([x * 16, y * 32, x * 16 + 15, y * 32 + 31], fill=col(c.bg, "#000000"))
            if c.data.strip(): d.text((x * 16, y * 32 + 3), c.data, font=font, fill=col(c.fg, "#ffffff"))
    img.save(f"build/terminale-{name}.png")
    rows = ["".join(scr.buffer[y][x].data for x in range(80)) for y in range(24)]
    print(f"--- {name} ---"); print("\n".join(rows))
    return "\n".join(rows)
if not until(b"[ok] scrivania in caratteri", 600): sys.exit("niente terminale")
until(b"\x1b[2J", 60)
s = socket.socket(socket.AF_UNIX); s.connect("build/terminale.sock")
# Un terminale legge sempre: se nessuno legge, la seriale si riempie e la scrivania aspetta.
threading.Thread(target=lambda: [None for _ in iter(lambda: s.recv(65536), b"")], daemon=True).start()
time.sleep(3)
ok = True
def check(name, *want):
    global ok
    t = shot(name)
    for w in want:
        print(("OK    " if w in t else "FALLITO ") + f"{name}: {w}")
        ok &= w in t
check("accesso", "Premi Invio per entrare")
s.sendall(b"\r")                  # accesso (utente senza password, come in test-cache-psp)
check("scrivania", "Tavolo 1")
s.sendall(b"\0")                  # Ctrl+Spazio: l'Indice
check("indice", "Cerca app, file e comandi")
s.sendall(b"file"); time.sleep(1); s.sendall(b"\r")
check("file", "Documenti", "F10 Menu")
s.sendall(b"\x1b[21~")            # F10: il ☰ del foglio davanti
check("menu", "Nuova cartella")
s.sendall(b"\x1b[A")              # ↑: dall'inizio all'ultima voce, la lista scorre
check("menu-fondo")
sys.exit(0 if ok else 1)
P
res=$?
kill $pid 2>/dev/null; wait $pid 2>/dev/null
grep -aF -e "[PANIC]" -e "[ECCEZIONE]" build/terminale.log && res=1
exit $res
