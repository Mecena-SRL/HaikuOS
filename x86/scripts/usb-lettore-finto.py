#!/usr/bin/env python3
"""Un lettore USB a due fessure che non esiste (Bulk-Only, un LUN per fessura), attaccato a QEMU col
protocollo usbredir. Come quelli veri non avvisa: che la scheda è stata tolta o cambiata lo dice solo
rispondendo al prossimo comando. Le schede sono file; si muovono scrivendo sullo standard input:

    metti FESSURA file | togli FESSURA | scambia FESSURA file N   (dopo N scritture, a metà lavoro)

    usb-lettore-finto.py presa.sock
    qemu ... -chardev socket,id=l,path=presa.sock -device usb-redir,chardev=l
"""
import os, select, socket, struct, sys

NAMES = ["", "Haiku", "Lettore di prova"]
BODY = bytes([9, 4, 0, 0, 2, 8, 6, 0x50, 0, 7, 5, 0x81, 2, 0, 2, 0, 7, 5, 2, 2, 0, 2, 0])
CONFIG = bytes([9, 2]) + struct.pack("<H", len(BODY) + 9) + bytes([1, 1, 0, 0x80, 50]) + BODY
DEVICE = struct.pack("<BBHBBBBHHHBBBB", 18, 1, 0x200, 0, 0, 0, 64, 0x1209, 0x0005, 0x100, 1, 2, 0, 1)
sock = sys.argv[1]
srv = socket.socket(socket.AF_UNIX)
if os.path.exists(sock): os.unlink(sock)
srv.bind(sock)
card, sense, fresh, swap = [None, None], [(0, 0), (0, 0)], [False, False], None
waits, out, cmd = [], [], None
ready, buf, typed = False, b"", b""
say = lambda *x: print("[lettore]", *x, flush=True)

def order(l):
    global swap
    w = l.split()
    if not w: return
    k = int(w[1])
    if w[0] == "scambia": swap = [k, w[2], int(w[3])]
    else: put(k, w[2] if w[0] == "metti" else None)
    say("fatto", l)

def put(k, name):
    if card[k]: card[k].close()
    card[k], fresh[k] = open(name, "r+b") if name else None, bool(name)

def send(kind, id, body=b"", data=b""):
    io.sendall(struct.pack("<IIQ" if ready else "<III", kind, len(body) + len(data), id) + body + data)

def tables():
    cls, sub, proto = bytearray(32), bytearray(32), bytearray(32)
    kind, size = bytearray(b"\xff" * 32), [0] * 32
    cls[0], sub[0], proto[0], kind[0], kind[16] = 8, 6, 0x50, 0, 0
    for x in (2, 17): kind[x], size[x] = 2, 512
    send(4, 0, struct.pack("<I", 1) + bytes(32) + cls + sub + proto)
    send(5, 0, bytes(kind + bytearray(64)) + struct.pack("<32H", *size))

def control(req, typ, val):
    if (typ, req) == (0x80, 6):
        k, i = val >> 8, val & 255
        if k == 1: return DEVICE
        if k == 2 and i == 0: return CONFIG
        if k == 3 and i < len(NAMES):
            s = NAMES[i].encode("utf-16le") if i else b"\x09\x04"
            return bytes([len(s) + 2, 3]) + s
        return None
    if (typ, req) == (0xA1, 0xFE): return bytes([len(card) - 1])
    return b"" if typ & 0x80 == 0 else None

def scsi(lun, cb, n):
    """Risposta, o None se il comando fallisce; per le scritture la posizione."""
    global swap
    op = cb[0]
    if op == 0x12:
        if cb[1] & 1: sense[lun] = (5, 0x24); return None
        return bytes([0, 0x80, 2, 2, 31, 0, 0, 0]) + b"HAIKU   " + b"FESSURA %d       " % lun + b"1.00"
    if op == 3:
        s, sense[lun] = sense[lun], (0, 0)
        return bytes([0x70, 0, s[0], 0, 0, 0, 0, 10, 0, 0, 0, 0, s[1], 0, 0, 0, 0, 0])
    if swap and op == 0x2A and lun == swap[0]:
        swap[2] -= 1
        if swap[2] < 0: put(lun, swap[1]); say("scambiata a metà"); swap = None
    if not card[lun]: sense[lun] = (2, 0x3A); return None
    if fresh[lun]: fresh[lun], sense[lun] = False, (6, 0x28); return None
    blocks = os.fstat(card[lun].fileno()).st_size // 512
    if op in (0, 0x35): return b""
    if op == 0x25: return struct.pack(">II", blocks - 1, 512)
    if op == 0x1A: return bytes([3, 0, 0, 0])
    if op in (0x28, 0x2A):
        at, = struct.unpack(">I", cb[2:6])
        if op == 0x2A: return at
        card[lun].seek(at * 512); return card[lun].read(n)
    sense[lun] = (5, 0x20); return None

def bulk(d):
    global cmd
    if cmd:  # i dati di una scrittura
        lun, at, tag, left = cmd
        if at is not None:
            card[lun].seek(at * 512); card[lun].write(d); card[lun].flush(); at += len(d) // 512
        left -= len(d); cmd = (lun, at, tag, left) if left > 0 else None
        if left <= 0: out.append(b"USBS" + tag + struct.pack("<IB", 0, at is None))
        return
    tag, n, flags, lun, cb = d[4:8], *struct.unpack("<IBB", d[8:14]), d[15:31]
    r = scsi(lun, cb, n)
    if n and not flags & 0x80: cmd = (lun, r, tag, n); return
    if n: out.append((r or b"")[:n])
    out.append(b"USBS" + tag + struct.pack("<IB", n - len((r or b"")[:n]), r is None))

def answer():
    while waits and out:
        id, n = waits.pop(0); d = out[0][:n]
        # Una risposta più lunga del pezzo chiesto continua nel prossimo; una finita giusta non ne manda uno vuoto.
        out[0] = out[0][n:]
        if not out[0]: out.pop(0)
        send(101, id, struct.pack("<BBHIH", 0x81, 0, len(d) & 0xFFFF, 0, len(d) >> 16), d)

def packet(kind, id, b):
    global ready
    if kind == 0:
        send(0, 0, b"lettore-finto".ljust(64, b"\0"), struct.pack("<I", 1 << 1 | 1 << 4 | 1 << 5 | 1 << 6)); ready = True
        tables(); send(1, 0, struct.pack("<BBBBHHH", 2, 0, 0, 0, 0x1209, 0x0005, 0x100))
    elif kind in (6, 7): tables(); send(8, id, bytes([0, 1]))
    elif kind in (9, 10): send(11, id, bytes([0, b[0], 0]))
    elif kind == 21:
        if any(w[0] == id for w in waits):
            waits[:] = [w for w in waits if w[0] != id]; send(101, id, struct.pack("<BBHIH", 0x81, 1, 0, 0, 0))
    elif kind == 100:
        ep, req, typ, _, val, idx, n = struct.unpack("<BBBBHHH", b[:10])
        r = control(req, typ, val)
        r = None if r is None else r[:n]
        send(100, id, struct.pack("<BBBBHHH", ep, req, typ, 4 if r is None else 0, val, idx, len(r or b"")), r or b"")
    elif kind == 101:
        ep, _, lo, _, hi = struct.unpack("<BBHIH", b[:10])
        if ep & 0x80: waits.append((id, hi << 16 | lo))
        else:
            d = b[10:]
            send(101, id, struct.pack("<BBHIH", ep, 0, len(d) & 0xFFFF, 0, len(d) >> 16)); bulk(d)
    answer()

srv.listen(1); io = None
try:
    while True:
        for f in select.select([io or srv, 0], [], [])[0]:
            if f == 0:
                t = os.read(0, 4096)
                if not t: sys.exit()
                typed += t
                while b"\n" in typed: l, typed = typed.split(b"\n", 1); order(l.decode())
            elif io is None: io = srv.accept()[0]
            else:
                b = io.recv(1 << 20)
                if not b: sys.exit()
                buf += b
                while len(buf) >= (h := 16 if ready else 12):
                    kind, n, id = struct.unpack("<IIQ" if h == 16 else "<III", buf[:h])
                    if len(buf) < h + n: break
                    b, buf = buf[h:h + n], buf[h + n:]
                    packet(kind, id, b)
except (BrokenPipeError, ConnectionResetError, KeyboardInterrupt):
    pass
