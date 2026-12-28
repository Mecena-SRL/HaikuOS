#!/usr/bin/env python3
"""Una webcam USB che non esiste, attaccata a QEMU col protocollo usbredir: immagine (UVC 1.0, 160x120 a 15 al
secondo, ognuna di un grigio solo e più chiara della precedente) e microfono (USB Audio 1, mono a 16 kHz: un 1 kHz) sullo
stesso dispositivo. Come certe vere rifiuta la negoziazione lunga e il comando della frequenza, e per dirlo ci mette 20 millesimi: chi
chiede intanto resta in fila dietro. La terza volta che
immagine e microfono vanno insieme si stacca, e torna dopo due secondi.

    usb-webcam-finta.py presa.sock
"""
import math, os, select, socket, struct, sys, time

W, H, FPS, HZ = 160, 120, 15, 16000
VIDEO, MIC = 0x81, 0x84
NAMES = ["", "Haiku", "Webcam di prova"]
ALTS = [0, 192, 640, 1024]  # byte al millesimo dell'immagine
w = lambda v: [v & 255, v >> 8]
d = lambda v: list(struct.pack("<I", v))

def config():
    c = [8, 11, 0, 2, 14, 3, 0, 0, 9, 4, 0, 0, 0, 14, 1, 0, 0, 13, 0x24, 1, 0, 1, *w(51), *d(48_000_000), 1, 1]
    c += [18, 0x24, 2, 1, 1, 2, 0, 0, 0, 0, 0, 0, 0, 0, 3, 0x0A, 0, 2, 11, 0x24, 5, 2, 1, 0, 0, 2, 0x40, 0x12, 0, 9, 0x24, 3, 3, 1, 1, 0, 2, 0]
    c += [9, 4, 1, 0, 0, 14, 2, 0, 0, 14, 0x24, 1, 1, *w(71), VIDEO, 0, 3, 0, 0, 0, 1, 0]
    c += [27, 0x24, 4, 1, 1, *b"YUY2\0\0\x10\0\x80\0\0\xaa\0\x38\x9b\x71", 16, 1, 0, 0, 0, 0]
    c += [30, 0x24, 5, 1, 0, *w(W), *w(H), *d(W * H * 16 * FPS), *d(W * H * 16 * FPS), *d(W * H * 2), *d(10**7 // FPS), 1, *d(10**7 // FPS)]
    for i, n in enumerate(ALTS[1:]): c += [9, 4, 1, i + 1, 1, 14, 2, 0, 0, 7, 5, VIDEO, 5, *w(n), 4]
    c += [8, 11, 2, 2, 1, 2, 0, 0, 9, 4, 2, 0, 0, 1, 1, 0, 0, 9, 0x24, 1, 0, 1, *w(38), 1, 3]
    c += [12, 0x24, 2, 1, 1, 2, 0, 1, 0, 0, 0, 0, 9, 0x24, 3, 3, 1, 1, 0, 5, 0, 8, 0x24, 6, 5, 1, 1, 3, 0]
    c += [9, 4, 3, 0, 0, 1, 2, 0, 0, 9, 4, 3, 1, 1, 1, 2, 0, 0, 7, 0x24, 1, 3, 1, 1, 0]
    c += [11, 0x24, 2, 1, 1, 2, 16, 1, HZ & 255, HZ >> 8, 0, 9, 5, MIC, 5, *w(36), 4, 0, 0, 7, 0x25, 1, 1, 0, 0, 0]
    return bytes([9, 2]) + struct.pack("<H", len(c) + 9) + bytes([4, 1, 0, 0x80, 250] + c)

CONFIG = config()
DEVICE = struct.pack("<BBHBBBBHHHBBBB", 18, 1, 0x200, 0xEF, 2, 1, 64, 0x1209, 0x0002, 0x100, 1, 2, 0, 1)
say = lambda *x: print("[webcam]", *x, flush=True)
if os.path.exists(sys.argv[1]): os.unlink(sys.argv[1])
srv = socket.socket(socket.AF_UNIX); srv.bind(sys.argv[1]); srv.listen(1)
io = srv.accept()[0]
ready, here, buf, alts, asked = False, False, b"", [0] * 4, bytes(26)
streams = {}  # endpoint: quando è partito, pacchetti mandati
part, shot = b"", 0
late = []  # rifiuti da mandare, e quando
both, out = 0, 1e9  # volte che vanno insieme, e quando si stacca
t0 = time.monotonic(); now = lambda: time.monotonic() - t0

def send(kind, id, body=b"", data=b""):
    io.sendall(struct.pack("<IIQ" if ready else "<III", kind, len(body) + len(data), id) + body + data)

def tables():
    kind, every, owner, size = bytearray(b"\xff" * 32), bytearray(32), bytearray(32), [0] * 32
    kind[0] = kind[16] = 0
    for ep, i, n in ((VIDEO, 1, ALTS[alts[1]]), (MIC, 3, 36 * alts[3])):
        if n: x = 16 | ep & 15; kind[x], every[x], owner[x], size[x] = 1, 4, i, n
    pad = lambda *v: bytes(v).ljust(32, b"\0")
    send(4, 0, struct.pack("<I", 4) + pad(0, 1, 2, 3) + pad(14, 14, 1, 1) + pad(1, 2, 1, 2) + pad())
    send(5, 0, bytes(kind + every + owner) + struct.pack("<32H", *size))

def control(req, typ, val, idx, n, data):
    """I byte della risposta, o None se la rifiuta."""
    global asked
    if (typ, req) == (0x80, 6):
        k, i = val >> 8, val & 255
        if k == 3 and i < len(NAMES):
            s = NAMES[i].encode("utf-16le") if i else b"\x09\x04"
            return bytes([len(s) + 2, 3]) + s
        return {1: DEVICE, 2: CONFIG}.get(k)
    if typ & 0x7F == 0x21 and idx == 1 and val >> 8 in (1, 2):
        if n != 26: say("negoziazione lunga rifiutata"); return None
        if typ == 0x21: asked = data; return b""
        return bytes([1, 0, 1, 1]) + struct.pack("<I", 10**7 // FPS) + bytes(10) + struct.pack("<II", W * H * 2, 640)
    if typ == 0x22: say("frequenza rifiutata", int.from_bytes(data, "little")); return None
    if idx == 5 << 8 | 2 and val >> 8 == 1: return b"" if typ == 0x21 else b"\0"
    return b"" if typ == 0 else None

def packet(ep, k):
    """Il pacchetto numero `k` di un endpoint, uno al millesimo."""
    global part, shot
    if ep == MIC: return b"".join(struct.pack("<h", int(8192 * math.sin(2 * math.pi * (16 * k + i) / 16))) for i in range(16))
    if not part:
        if k * FPS < shot * 1000: return b""
        part = bytes([16 + shot % 8 * 24, 128]) * (W * H)
    n = ALTS[alts[1]] - 2; p, part = part[:n], part[n:]
    head = bytes([2, 0x80 | shot & 1 | (2 if not part else 0)])
    if not part: shot += 1
    return head + p

def tick():
    global here, part, shot
    t = now(); on = ready and not out <= t < out + 2
    if on and not here:
        tables(); send(1, 0, struct.pack("<BBBBHHH", 2, 0xEF, 2, 1, 0x1209, 0x0002, 0x100)); say("attaccata")
    if here and not on:
        send(2, 0); say("staccata con accesi", *(hex(e) for e in streams)); streams.clear()
    here = on
    while late and late[0][0] <= t: send(*late.pop(0)[1])
    for ep, s in streams.items():
        while s[0] + s[1] * 0.001 <= t:
            b = packet(ep, s[1]); s[1] += 1
            send(102, s[1], struct.pack("<BBH", ep, 0, len(b)), b)

def told(kind, id, b):
    global ready, part, shot, both, out
    if kind == 0: send(0, 0, b"usb-webcam-finta".ljust(64, b"\0"), struct.pack("<I", 1 << 1 | 1 << 4 | 1 << 5 | 1 << 6)); ready = True
    elif kind in (6, 7): alts[:] = [0] * 4; tables(); send(8, id, bytes([0, 1]))
    elif kind == 9: alts[b[0]] = b[1]; say("interfaccia", *b[:2]); tables(); send(11, id, bytes([0, b[0], b[1]]))
    elif kind == 10: send(11, id, bytes([0, b[0], alts[b[0]]]))
    elif kind == 12:
        streams[b[0]] = [now(), 0]; send(14, id, bytes([0, b[0]]))
        if b[0] == VIDEO: part, shot = b"", 0
        both += len(streams) == 2; say("parte", hex(b[0]))
        if both == 3 and out == 1e9: out = now() + 1
    elif kind == 13: say("ferma", hex(b[0])); streams.pop(b[0], None); send(14, id, bytes([0, b[0]]))
    elif kind == 100:
        ep, req, typ, _, val, idx, n = struct.unpack("<BBBBHHH", b[:10])
        r = control(req, typ, val, idx, n, b[10:])
        r = None if r is None else r[:n]
        size = n if typ < 0x80 and r is not None else len(r or b"")
        r = (100, id, struct.pack("<BBBBHHH", ep, req, typ, 4 if r is None else 0, val, idx, size), r)
        late.append((now() + 0.02, r[:3])) if r[3] is None else send(*r)

try:
    while True:
        if select.select([io], [], [], 0.0005)[0]:
            b = io.recv(1 << 16)
            if not b: break
            buf += b
            while len(buf) >= (h := 16 if ready else 12):  # dopo i saluti i numeri sono a 64 bit
                kind, n, id = struct.unpack("<IIQ" if h == 16 else "<III", buf[:h])
                if len(buf) < h + n: break
                told(kind, id, buf[h:h + n]); buf = buf[h + n:]
        tick()
except (BrokenPipeError, ConnectionResetError, KeyboardInterrupt):
    pass
