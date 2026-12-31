#!/usr/bin/env python3
"""Uno schermo a tocco USB che non esiste, attaccato a QEMU col protocollo usbredir. Come quelli veri: accanto
al tocco dichiara un mouse, tiene due dita per report (la terza va nel report dopo) e finché non lo si mette
nel modo a più dita non dice niente. Le dita le muove chi scrive sullo standard input, una riga per volta:

    giu ID X Y | muovi ID X Y | su ID     (X e Y da 0 a 1: la parte di schermo)

    usb-tocco-finto.py presa.sock [tasti]

Con «tasti» è invece un ricevitore senza fili: tastiera a un bit per tasto, mouse a 16 bit e tasti
multimediali in un'interfaccia sola, senza protocollo boot. Le righe sono i report, in esadecimale.
    qemu ... -chardev socket,id=t,path=presa.sock -device usb-redir,chardev=t
"""
import os, select, socket, struct, sys

NAMES = ["", "Haiku", "Schermo di prova"]
finger = [0x05, 0x0D, 0x09, 0x22, 0xA1, 2, 0x09, 0x42, 0x09, 0x47, 0x15, 0, 0x25, 1, 0x75, 1, 0x95, 2, 0x81, 2, 0x95, 6, 0x81, 3,
          0x09, 0x51, 0x25, 0x7F, 0x75, 8, 0x95, 1, 0x81, 2, 0x05, 1, 0x09, 0x30, 0x26, 0xFF, 0x0F, 0x75, 16, 0x81, 2, 0x09, 0x31, 0x26, 0xFF, 0x07, 0x81, 2, 0xC0]
REPORT = bytes([0x05, 1, 0x09, 2, 0xA1, 1, 0x85, 2, 0x09, 1, 0xA1, 0, 0x05, 9, 0x19, 1, 0x29, 3, 0x15, 0, 0x25, 1, 0x75, 1, 0x95, 3, 0x81, 2, 0x95, 5, 0x81, 3,
                0x05, 1, 0x09, 0x30, 0x09, 0x31, 0x15, 0x81, 0x25, 0x7F, 0x75, 8, 0x95, 2, 0x81, 6, 0xC0, 0xC0]
               + [0x05, 0x0D, 0x09, 4, 0xA1, 1, 0x85, 1] + finger * 2
               + [0x05, 0x0D, 0x09, 0x54, 0x25, 0x7F, 0x75, 8, 0x95, 1, 0x81, 2, 0x85, 3, 0x09, 0x55, 0x25, 10, 0xB1, 2, 0xC0]
               + [0x05, 0x0D, 0x09, 0x0E, 0xA1, 1, 0x85, 5, 0x09, 0x52, 0x09, 0x53, 0x15, 0, 0x25, 10, 0x75, 8, 0x95, 2, 0xB1, 2, 0xC0])
TASTI = sys.argv[2:] == ["tasti"]
if TASTI:  # lo stesso descrittore di `COMBO` in usb/src/hid.rs
    NAMES[2] = "Ricevitore di prova"
    REPORT = bytes([5, 1, 9, 6, 0xA1, 1, 0x85, 1, 5, 7, 0x19, 0xE0, 0x29, 0xE7, 0x15, 0, 0x25, 1, 0x75, 1, 0x95, 8, 0x81, 2,
        0x19, 0, 0x29, 0x77, 0x95, 0x78, 0x81, 2, 0xC0,
        5, 1, 9, 2, 0xA1, 1, 0x85, 2, 9, 1, 0xA1, 0, 5, 9, 0x19, 1, 0x29, 5, 0x15, 0, 0x25, 1, 0x75, 1, 0x95, 5, 0x81, 2,
        0x95, 3, 0x81, 1, 5, 1, 9, 0x30, 9, 0x31, 0x16, 1, 0x80, 0x26, 0xFF, 0x7F, 0x75, 16, 0x95, 2, 0x81, 6,
        9, 0x38, 0x15, 0x81, 0x25, 0x7F, 0x75, 8, 0x95, 1, 0x81, 6, 0xC0, 0xC0,
        5, 12, 9, 1, 0xA1, 1, 0x85, 3, 0x15, 0, 0x26, 0xFF, 3, 0x19, 0, 0x2A, 0xFF, 3, 0x75, 16, 0x95, 1, 0x81, 0, 0xC0])
BODY = bytes([9, 4, 0, 0, 1, 3, 0, 0, 0, 9, 0x21, 0x11, 1, 0, 1, 0x22]) + struct.pack("<H", len(REPORT)) + bytes([7, 5, 0x81, 3, 64, 0, 4])
CONFIG = bytes([9, 2]) + struct.pack("<H", len(BODY) + 9) + bytes([1, 1, 0, 0x80, 50]) + BODY
DEVICE = struct.pack("<BBHBBBBHHHBBBB", 18, 1, 0x200, 0, 0, 0, 64, 0x1209, 0x0003, 0x100, 1, 2, 0, 1)

sock = sys.argv[1]
srv = socket.socket(socket.AF_UNIX)
if os.path.exists(sock): os.unlink(sock)
srv.bind(sock); srv.listen(1)
io = srv.accept()[0]
ready = listening = False
mode, down, held = 0, {}, []
say = lambda *x: print("[vetro]", *x, flush=True)

def send(kind, id, body=b"", data=b""):
    io.sendall(struct.pack("<IIQ" if ready else "<III", kind, len(body) + len(data), id) + body + data)

def tables():
    cls = bytearray(32); cls[0] = 3
    kind, every, size = bytearray(b"\xff" * 32), bytearray(32), [0] * 32
    kind[0] = kind[16] = 0
    kind[17], every[17], size[17] = 3, 4, 64
    send(4, 0, struct.pack("<I", 1) + bytes(32) + cls + bytes(64))
    send(5, 0, bytes(kind + every + bytearray(32)) + struct.pack("<32H", *size))

def control(req, typ, val, idx, n, data):
    global mode
    if (typ, req) == (0x80, 6):
        k, i = val >> 8, val & 255
        if k == 1: return DEVICE
        if k == 2 and i == 0: return CONFIG
        if k == 3 and i < len(NAMES):
            s = NAMES[i].encode("utf-16le") if i else b"\x09\x04"
            return bytes([len(s) + 2, 3]) + s
        return None
    if (typ, req, val) == (0x81, 6, 0x2200): return REPORT
    if (typ, req) == (0xA1, 1): return {0x305: bytes([5, mode, 7]), 0x303: bytes([3, 10])}.get(val)
    if (typ, req) == (0x21, 9) and val == 0x305:
        mode = data[1]; say("modo", mode, "identificativo", data[2])
        return b""
    if typ & 0x60 == 0x40: say("RICHIESTA VENDOR", hex(typ), req)
    return b"" if typ == 0 else None

def flush():
    while listening and held:
        d = held.pop(0); send(103, 0, struct.pack("<BBH", 0x81, 0, len(d)), d)

def frame(lifted=()):
    """Un istante: tutte le dita, e quelle appena alzate. Due per report, il conteggio solo nel primo."""
    if mode != 2: return say("in modo mouse: niente dita")
    f = [(1, i, x, y) for i, (x, y) in down.items()] + [(0, i, x, y) for i, x, y in lifted]
    for k in range(0, len(f), 2):
        r = bytes([1])
        for t, i, x, y in (f[k:k + 2] + [(0, 0, 0, 0)])[:2]:
            r += struct.pack("<BBHH", t | 2, i, int(x * 4095), int(y * 2047))
        held.append(r + bytes([len(f) if k == 0 else 0]))
    flush()

def packet(kind, id, b):
    global ready, listening
    if kind == 0:
        send(0, 0, b"schermo-finto".ljust(64, b"\0"), struct.pack("<I", 1 << 1 | 1 << 4 | 1 << 5 | 1 << 6)); ready = True
        tables(); send(1, 0, struct.pack("<BBBBHHH", 1, 0, 0, 0, 0x1209, 0x0003, 0x100))
    elif kind in (6, 7): tables(); send(8, id, bytes([0, 1]))
    elif kind in (9, 10): send(11, id, bytes([0, b[0], 0]))
    elif kind in (15, 16):
        listening = kind == 15
        send(17, id, bytes([0, b[0]])); flush()
    elif kind == 100:
        ep, req, typ, _, val, idx, n = struct.unpack("<BBBBHHH", b[:10])
        r = control(req, typ, val, idx, n, b[10:])
        r = None if r is None else r[:n]
        send(100, id, struct.pack("<BBBBHHH", ep, req, typ, 4 if r is None else 0, val, idx, n if typ < 0x80 and r is not None else len(r or b"")), r or b"")

buf, line = b"", b""
try:
    while True:
        r = select.select([io, 0], [], [])[0]
        if 0 in r:
            b = os.read(0, 4096)
            if not b: break
            line += b
            while b"\n" in line:
                l, line = line.split(b"\n", 1)
                w = l.decode().split()
                if TASTI: held.append(bytes.fromhex(l.decode())); flush()
                elif w[0] == "su": frame([(int(w[1]), *down.pop(int(w[1])))])
                else: down[int(w[1])] = (float(w[2]), float(w[3])); frame()
        if io in r:
            b = io.recv(1 << 16)
            if not b: break
            buf += b
            while len(buf) >= (h := 16 if ready else 12):
                kind, n, id = struct.unpack("<IIQ" if h == 16 else "<III", buf[:h])
                if len(buf) < h + n: break
                b = buf[h:h + n]; buf = buf[h + n:]
                packet(kind, id, b)
except (BrokenPipeError, ConnectionResetError, KeyboardInterrupt):
    pass
