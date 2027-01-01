#!/usr/bin/env python3
"""Una scheda tipo Arduino che non esiste (CDC-ACM), attaccata a QEMU col protocollo usbredir. Come quelle
vere tace finché nessuno apre la porta (DTR); poi saluta e rimanda in maiuscolo ogni riga. «tanto» fa
arrivare 20000 byte, «sordo» le fa rifiutare tutto quello che segue.

    usb-seriale-finta.py presa.sock [ch340]

Con «ch340» è una copia economica: stessa voce, ma dietro un WCH CH340, col suo protocollo.
    qemu ... -chardev socket,id=f,path=presa.sock -device usb-redir,chardev=f
"""
import os, socket, struct, sys

NAMES = ["", "Haiku", "Scheda di prova"]
# CDC: controllo (con l'interrupt per le notifiche) e dati, legati dal descrittore d'unione.
BODY = bytes([8, 11, 0, 2, 2, 2, 1, 0, 9, 4, 0, 0, 1, 2, 2, 1, 0, 5, 0x24, 0, 0x10, 1, 5, 0x24, 1, 0, 1, 4, 0x24, 2, 6, 5, 0x24, 6, 0, 1,
              7, 5, 0x82, 3, 8, 0, 16, 9, 4, 1, 0, 2, 10, 0, 0, 0, 7, 5, 4, 2, 64, 0, 0, 7, 5, 0x83, 2, 64, 0, 0])
CONFIG = bytes([9, 2]) + struct.pack("<H", len(BODY) + 9) + bytes([2, 1, 0, 0x80, 50]) + BODY
DEVICE = struct.pack("<BBHBBBBHHHBBBB", 18, 1, 0x110, 0xEF, 2, 1, 64, 0x1209, 0x0004, 0x100, 1, 2, 0, 1)
CH340 = sys.argv[2:] == ["ch340"]
if CH340:
    BODY = bytes([9, 4, 0, 0, 3, 255, 1, 2, 0, 7, 5, 0x82, 2, 32, 0, 0, 7, 5, 2, 2, 32, 0, 0, 7, 5, 0x81, 3, 8, 0, 1])
    CONFIG = bytes([9, 2]) + struct.pack("<H", len(BODY) + 9) + bytes([1, 1, 0, 0x80, 50]) + BODY
    DEVICE = struct.pack("<BBHBBBBHHHBBBB", 18, 1, 0x110, 0xFF, 0, 0, 8, 0x1A86, 0x7523, 0x254, 0, 2, 0, 1)
CLS, VID, PID, REV = ((0xFF, 0, 0), 0x1A86, 0x7523, 0x254) if CH340 else ((0xEF, 2, 1), 0x1209, 0x0004, 0x100)
IN = 0x82 if CH340 else 0x83
sock = sys.argv[1]
srv = socket.socket(socket.AF_UNIX)
if os.path.exists(sock): os.unlink(sock)
srv.bind(sock); srv.listen(1)
io = srv.accept()[0]
ready = deaf = False
waits, out, line = [], b"", b""
say = lambda *x: print("[scheda]", *x, flush=True)

def send(kind, id, body=b"", data=b""):
    io.sendall(struct.pack("<IIQ" if ready else "<III", kind, len(body) + len(data), id) + body + data)

def tables():
    iface, cls, sub, proto = [bytearray(32) for _ in range(4)]
    kind, every, owner, size = bytearray(b"\xff" * 32), bytearray(32), bytearray(32), [0] * 32
    kind[0] = kind[16] = 0
    if CH340:
        cls[0], sub[0], proto[0] = 255, 1, 2
        kind[17], every[17], size[17] = 3, 1, 8
        for x in (2, 18): kind[x], size[x] = 2, 32
    else:
        iface[1], cls[0], cls[1], sub[0], proto[0] = 1, 2, 10, 2, 1
        kind[18], every[18], size[18] = 3, 16, 8
        for x in (4, 19): kind[x], owner[x], size[x] = 2, 1, 64
    send(4, 0, struct.pack("<I", 1 if CH340 else 2) + iface + cls + sub + proto)
    send(5, 0, bytes(kind + every + owner) + struct.pack("<32H", *size))

def control(req, typ, val, idx, data):
    global out
    if (typ, req) == (0x80, 6):
        k, i = val >> 8, val & 255
        if k == 1: return DEVICE
        if k == 2 and i == 0: return CONFIG
        if k == 3 and i < len(NAMES):
            s = NAMES[i].encode("utf-16le") if i else b"\x09\x04"
            return bytes([len(s) + 2, 3]) + s
        return None
    if CH340 and typ == 0x40:
        say(f"ch340 {req:02x} {val:04x} {idx:04x}")
        if req == 0xA4:
            say("DTR", int(not val & 0x20))
            if not val & 0x20: out += b"pronta\r\n"
        return b""
    if (typ, req, idx) == (0x21, 0x20, 0) and not CH340:
        say("velocità", *struct.unpack("<IBBB", data)); return b""
    if (typ, req, idx) == (0x21, 0x22, 0):
        say("DTR", val & 1)
        if val & 1: out += b"pronta\r\n"
        return b""
    say("richiesta", hex(typ), req) if typ & 0x60 else None
    return b"" if typ == 0 else None

def answer():
    global out
    while waits and out:
        id, n = waits.pop(0); d, out = out[:n], out[n:]
        send(101, id, struct.pack("<BBHIH", IN, 0, len(d), 0, 0), d)

def packet(kind, id, b):
    global ready, out, line, deaf
    if kind == 0:
        send(0, 0, b"seriale-finta".ljust(64, b"\0"), struct.pack("<I", 1 << 1 | 1 << 4 | 1 << 5 | 1 << 6)); ready = True
        tables(); send(1, 0, struct.pack("<BBBBHHH", 1, *CLS, VID, PID, REV))
    elif kind in (6, 7): tables(); send(8, id, bytes([0, 1]))
    elif kind in (9, 10): send(11, id, bytes([0, b[0], 0]))
    elif kind in (15, 16): send(17, id, bytes([0, b[0]]))
    elif kind == 21:
        if any(w[0] == id for w in waits):
            waits[:] = [w for w in waits if w[0] != id]; send(101, id, struct.pack("<BBHIH", IN, 1, 0, 0, 0))
    elif kind == 100:
        ep, req, typ, _, val, idx, n = struct.unpack("<BBBBHHH", b[:10])
        r = control(req, typ, val, idx, b[10:])
        r = None if r is None else r[:n]
        send(100, id, struct.pack("<BBBBHHH", ep, req, typ, 4 if r is None else 0, val, idx, n if typ < 0x80 and r is not None else len(r or b"")), r or b"")
    elif kind == 101:
        ep, _, lo, _, hi = struct.unpack("<BBHIH", b[:10])
        if ep & 0x80: waits.append((id, hi << 16 | lo))
        else:
            d = b[10:]
            send(101, id, struct.pack("<BBHIH", ep, 4 if deaf else 0, 0 if deaf else len(d), 0, 0))
            line += b"" if deaf else d
            while b"\r\n" in line:
                l, line = line.split(b"\r\n", 1)
                say("riga", l.decode(errors="replace"))
                if l == b"sordo": deaf = True
                out += (b"0123456789" * 2000 if l == b"tanto" else l.upper()) + b"\r\n"
    answer()

buf = b""
try:
    while b := io.recv(1 << 16):
        buf += b
        while len(buf) >= (h := 16 if ready else 12):
            kind, n, id = struct.unpack("<IIQ" if h == 16 else "<III", buf[:h])
            if len(buf) < h + n: break
            b = buf[h:h + n]; buf = buf[h + n:]
            packet(kind, id, b)
except (BrokenPipeError, ConnectionResetError, KeyboardInterrupt):
    pass
