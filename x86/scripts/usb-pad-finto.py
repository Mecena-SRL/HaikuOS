#!/usr/bin/env python3
"""Un controller di gioco USB che non esiste, attaccato a QEMU col protocollo usbredir: `x360` (Xbox 360 col
cavo), `pro` (Switch Pro, con la stretta di mano e la memoria da leggere) o `hid` (senza marca: si descrive da
sé, e ha solo l'endpoint d'ingresso). O un trackpad di Apple: `mac` (MacBook Pro Retina 2012) e `magic` (Magic
Trackpad 2, che la prima volta rifiuta i dati grezzi). Lo muove chi scrive sullo standard input, una riga per volta:

    premi NOMI | leva X Y | destra X Y | lascia     (NOMI: a b x y su giu sin des lb rb rt guida; X e Y da -1 a 1)
    dita PULSANTE X,Y X,Y ...                       (i trackpad: coordinate loro, y in su)

    usb-pad-finto.py x360 presa.sock
    qemu ... -chardev socket,id=t,path=presa.sock -device usb-redir,chardev=t
"""
import os, select, socket, struct, sys

kind, sock = sys.argv[1:]
eps = [(0x81, 32, 4), (0x01, 32, 8)] if kind == "x360" else [(0x81, 64, 8), (0x01, 64, 8)] if kind == "pro" else [(0x81, 64, 4)]
PAD = kind in ("mac", "magic")
vid, pid = {"x360": (0x045E, 0x028E), "pro": (0x057E, 0x2009), "hid": (0x1209, 0x0004), "mac": (0x05AC, 0x0262), "magic": (0x05AC, 0x0265)}[kind]
NAMES = ["", "Haiku", "Controller di prova"]
REPORT = bytes([5, 1, 9, 5, 0xA1, 1, 9, 0x30, 9, 0x31, 9, 0x32, 9, 0x35, 0x15, 0, 0x26, 0xFF, 0, 0x75, 8, 0x95, 4, 0x81, 2, 9, 0x39, 0x25, 7, 0x75, 4, 0x95, 1, 0x81, 0x42,
                5, 9, 0x19, 1, 0x29, 13, 0x25, 1, 0x75, 1, 0x95, 13, 0x81, 2, 0x75, 7, 0x95, 1, 0x81, 3, 0xC0])
cls = (0xFF, 0x5D, 1) if kind == "x360" else (3, 1, 2) if PAD else (3, 0, 0)
BODY = bytes([9, 4, 0, 0, len(eps), *cls, 0]) + (b"" if kind == "x360" else bytes([9, 0x21, 0x11, 1, 0, 1, 0x22]) + struct.pack("<H", len(REPORT))) \
    + b"".join(struct.pack("<4BHB", 7, 5, a, 3, m, i) for a, m, i in eps)
CONFIG = bytes([9, 2]) + struct.pack("<H", len(BODY) + 9) + bytes([1, 1, 0, 0x80, 250]) + BODY
DEVICE = struct.pack("<BBHBBBBHHHBBBB", 18, 1, 0x200, 0, 0, 0, 64, vid, pid, 0x100, 1, 2, 0, 1)

srv = socket.socket(socket.AF_UNIX)
if os.path.exists(sock): os.unlink(sock)
srv.bind(sock); srv.listen(1)
io = srv.accept()[0]
ready = listening = raw = refused = False
held, down, left, right, count = [], set(), (0, 0), (0, 0), 0
say = lambda *x: print("[pad]", *x, flush=True)

def send(kind, id, body=b"", data=b""):
    io.sendall(struct.pack("<IIQ" if ready else "<III", kind, len(body) + len(data), id) + body + data)

def tables():
    c = bytearray(32); c[0] = cls[0]
    t, every, size = bytearray(b"\xff" * 32), bytearray(32), [0] * 32
    t[0] = t[16] = 0
    for a, m, i in eps:
        k = (a & 15) + (16 if a & 0x80 else 0)
        t[k], every[k], size[k] = 3, i, m
    send(4, 0, struct.pack("<I", 1) + bytes(32) + c + bytes(64))
    send(5, 0, bytes(t + every + bytearray(32)) + struct.pack("<32H", *size))

def control(req, typ, val, idx, n, data):
    global raw, refused
    if PAD and (typ, req) == (0xA1, 1): return bytes([1 if raw else 8]) + bytes(7)
    if PAD and (typ, req) == (0x21, 9):
        if kind == "magic" and not refused: refused = True; say("rifiuta"); return None
        raw = data == b"\2\1" if kind == "magic" else val == 0x300 and idx == 0 and data[0] == 1
        say("modo", "grezzo" if raw else "mouse")
        return b""
    if (typ, req) == (0x80, 6):
        k, i = val >> 8, val & 255
        if k == 1: return DEVICE
        if k == 2 and i == 0: return CONFIG
        if k == 3 and i < len(NAMES):
            s = NAMES[i].encode("utf-16le") if i else b"\x09\x04"
            return bytes([len(s) + 2, 3]) + s
        return None
    if (typ, req, val) == (0x81, 6, 0x2200): return REPORT
    # Il controller Xbox la conosce, gli altri no.
    if (typ, req, val) == (0xC1, 1, 0x100) and kind == "x360": say("inizio"); return bytes(20)
    return b"" if typ in (0, 1, 2) else None

def flush():
    while listening and held:
        d = held.pop(0)
        # Un pacchetto per volta: QEMU riunisce fino a quello corto.
        for p in (d[i:i + 64] for i in range(0, len(d), 64)): send(103, 0, struct.pack("<BBH", 0x81, 0, len(p)), p)

def bits(order): return sum(1 << k for n, k in order.items() if n in down)
def half(v): return max(-32768, min(32767, int(v * 32767)))

def pro_state():
    """Tasti e leve dello Switch Pro, dal byte 3: centro 2048, 1536 per parte."""
    b = bits({"x": 1, "y": 0, "b": 3, "a": 2, "rb": 6, "rt": 7, "guida": 12, "giu": 16, "su": 17, "des": 18, "sin": 19, "lb": 22})
    p = lambda v: (lambda x, y: bytes([x & 255, x >> 8 | (y & 15) << 4, y >> 4]))(2048 + int(v[0] * 1536), 2048 - int(v[1] * 1536))
    return struct.pack("<I", b)[:3] + p(left) + p(right)

def state():
    global count
    count += 1
    if kind == "x360":
        b = bits({"su": 0, "giu": 1, "sin": 2, "des": 3, "lb": 8, "rb": 9, "guida": 10, "a": 12, "b": 13, "x": 14, "y": 15})
        held.append(struct.pack("<BBHBBhhhh", 0, 20, b, 0, 255 if "rt" in down else 0, half(left[0]), half(-left[1]), half(right[0]), half(-right[1])) + bytes(6))
    elif kind == "pro":
        held.append((bytes([0x30, count & 255, 0x91]) + pro_state()).ljust(64, b"\0"))
    else:
        x, y = ("des" in down) - ("sin" in down), ("giu" in down) - ("su" in down)
        hat = {(0, -1): 0, (1, -1): 1, (1, 0): 2, (1, 1): 3, (0, 1): 4, (-1, 1): 5, (-1, 0): 6, (-1, -1): 7}.get((x, y), 8)
        b = bits({"a": 0, "b": 1, "x": 3, "y": 4, "lb": 6, "rb": 7, "rt": 9, "guida": 12})
        held.append(bytes([int(127.5 + 127.5 * v) for v in (*left, *right)]) + struct.pack("<I", hat | b << 4)[:3])
    flush()

def fingers(button, at):
    at = [tuple(int(v) for v in p.split(",")) for p in at]
    if not raw: held.append(bytes([2, button, 1, 1, 0, 0, 0, 0] if kind == "magic" else [button, 1, 1, 0, 0, 0, 0, 0]))
    elif kind == "mac":
        held.append(bytes(15) + bytes([button]) + bytes(14) + b"".join(struct.pack("<3h10xh10x", 0, x, y, 80) for x, y in at))
    else:
        held.append(bytes([2, button]) + bytes(10) + b"".join(struct.pack("<I", x & 0x1FFF | (y & 0x1FFF) << 13 | 1 << 31) + bytes([9, 9, 20, 30, k + 1]) for k, (x, y) in enumerate(at)))
    flush()

CAL = [0x600, 0x600, 0x800, 0x800, 0x600, 0x600]
def output(d):
    """Quello che il computer manda al controller."""
    if kind == "x360": return say("fuori", d.hex(" "))
    if d[0] == 0x80:
        say("stretta", d[1])
        if d[1] != 4: held.append(bytes([0x81, d[1]]).ljust(64, b"\0"))
    elif d[0] == 1:
        data = b""
        if d[10] == 0x10:
            at = d[11] | d[12] << 8
            n = b"".join(bytes([a & 255, a >> 8 | (b & 15) << 4, b >> 4]) for a, b in zip(CAL[::2], CAL[1::2]))
            if at == 0x6046: n = n[3:] + n[:3]
            data = d[11:16] + (b"\xff\xff" if at >= 0x8000 else n)
        say("comando", hex(d[10]), d[11:16].hex(" ") if d[10] == 0x10 else d[11])
        held.append((bytes([0x21, 0, 0x91]) + pro_state() + bytes([0, 0x80, d[10]]) + data).ljust(64, b"\0"))
    elif d[0] == 0x10: say("trema", d[2:10].hex(" "))
    flush()

def packet(k, id, b):
    global ready, listening
    if k == 0:
        send(0, 0, b"controller-finto".ljust(64, b"\0"), struct.pack("<I", 1 << 1 | 1 << 4 | 1 << 5 | 1 << 6)); ready = True
        tables(); send(1, 0, struct.pack("<BBBBHHH", 1, 0, 0, 0, vid, pid, 0x100))
    elif k in (6, 7): tables(); send(8, id, bytes([0, 1]))
    elif k in (9, 10): send(11, id, bytes([0, b[0], 0]))
    elif k in (15, 16):
        listening = k == 15
        send(17, id, bytes([0, b[0]])); flush()
    elif k == 100:
        ep, req, typ, _, val, idx, n = struct.unpack("<BBBBHHH", b[:10])
        r = control(req, typ, val, idx, n, b[10:])
        r = None if r is None else r[:n]
        send(100, id, struct.pack("<BBBBHHH", ep, req, typ, 4 if r is None else 0, val, idx, n if typ < 0x80 and r is not None else len(r or b"")), r or b"")
    elif k == 103:
        ep, _, n = struct.unpack("<BBH", b[:4])
        send(103, id, struct.pack("<BBH", ep, 0, n)); output(b[4:])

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
                if w[0] == "dita": fingers(int(w[1]), w[2:]); continue
                if w[0] == "premi": down = set(w[1:])
                elif w[0] == "leva": left = (float(w[1]), float(w[2]))
                elif w[0] == "destra": right = (float(w[1]), float(w[2]))
                else: down, left, right = set(), (0, 0), (0, 0)
                state()
        if io in r:
            b = io.recv(1 << 16)
            if not b: break
            buf += b
            while len(buf) >= (h := 16 if ready else 12):
                k, n, id = struct.unpack("<IIQ" if h == 16 else "<III", buf[:h])
                if len(buf) < h + n: break
                b = buf[h:h + n]; buf = buf[h + n:]
                packet(k, id, b)
except (BrokenPipeError, ConnectionResetError, KeyboardInterrupt):
    pass
