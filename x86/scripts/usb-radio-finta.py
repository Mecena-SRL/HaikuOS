#!/usr/bin/env python3
"""Una radio USB che non esiste, attaccata a QEMU col protocollo usbredir. SIGUSR1 la stacca e la riattacca.

    usb-radio-finta.py presa.sock bt|wifi [firmware]

bt: controller Bluetooth full speed, risponde ai comandi HCI dell'avvio. wifi: chiavetta AR9271, con il chip
simulato dei test (`wifi/tests/ar9271.rs`) dietro HTC e WMI; controlla che il firmware arrivi intero, e in
aria ci sono due reti: «Casa» (aperta, ci si collega) e «Officina».
"""
import os, select, signal, socket, struct, sys

sock, kind = sys.argv[1], sys.argv[2]
WIFI = kind == "wifi"
SPEED, MPS = (2, 512) if WIFI else (1, 64)
VID, PID = (0x0CF3, 0x9271) if WIFI else (0x0A12, 0x0001)
CLASS = (0xFF, 0, 0) if WIFI else (0xE0, 1, 1)
# (endpoint, tipo, intervallo, misura)
EPS = [(0x01, 2, 0, 512), (0x82, 2, 0, 512), (0x83, 3, 1, 64), (0x04, 3, 1, 64)] if WIFI else [(0x81, 3, 1, 16), (0x82, 2, 0, 64), (0x02, 2, 0, 64)]
NAMES = ["", "Haiku", kind, "1"]
c = [9, 4, 0, 0, len(EPS), *CLASS, 0]
for a, t, v, s in EPS: c += [7, 5, a, t, s & 255, s >> 8, v]
CONFIG = bytes([9, 2]) + struct.pack("<H", len(c) + 9) + bytes([1, 1, 0, 0x80, 50] + c)
DEVICE = struct.pack("<BBHBBBBHHHBBBB", 18, 1, 0x200, *CLASS, 64, VID, PID, 0x108, 1, 2, 3, 1)

if os.path.exists(sock): os.unlink(sock)
srv = socket.socket(socket.AF_UNIX); srv.bind(sock); srv.listen(1)
io = srv.accept()[0]
ready, plugged, want, cfg, buf, waits, rx = False, False, True, 0, b"", [], []
# Pacchetti interrupt tenuti finché il sistema non ascolta: QEMU butta quelli arrivati prima.
open_, held = False, []
say = lambda *x: print(f"[{kind}]", *x, flush=True)

def toggle(*_):
    global want
    want = not want
signal.signal(signal.SIGUSR1, toggle)

def die(why):
    say("SBAGLIATO:", why); sys.exit(1)

def send(k, id, body=b"", data=b""):
    io.sendall(struct.pack("<IIQ" if ready else "<III", k, len(body) + len(data), id) + body + data)

def interrupt(ep, b):
    size = dict((e[0], e[3]) for e in EPS)[ep]
    for i in range(0, len(b), size):
        p = b[i:i + size]
        held.append(struct.pack("<BBH", ep, 0, len(p)) + p)
    flush()

def flush():
    while open_ and held: send(103, 0, held.pop(0))

def tables():
    iface, cls, sub, proto = [bytearray(32) for _ in range(4)]
    cls[0], sub[0], proto[0] = CLASS
    kinds, every, owner, size = bytearray(b"\xff" * 32), bytearray(32), bytearray(32), [0] * 32
    kinds[0] = kinds[16] = 0
    for e, t, v, s in EPS:
        x = (e & 0x80) >> 3 | e & 15
        kinds[x], every[x], size[x] = t, v, s
    send(4, 0, struct.pack("<I", 1) + iface + cls + sub + proto)
    send(5, 0, bytes(kinds + every + owner) + struct.pack("<32H", *size))

def hci(b):
    op, n = struct.unpack("<HB", b[:3])
    if n != len(b) - 3: die("comando HCI")
    ret = {0x1001: bytes([12, 0, 0, 12, 0x0A, 0, 1, 0]), 0x1009: bytes([6, 5, 4, 3, 2, 0xA0])}.get(op, b"")
    interrupt(0x81, bytes([0x0E, 4 + len(ret), 1]) + struct.pack("<H", op) + b"\0" + ret)

class Chip:
    """Firmware e registri dell'AR9271."""
    OWN, AP = bytes([0, 0x22, 0x33, 0x44, 0x55, 0x66]), bytes([2, 0x11, 0x22, 0x33, 0x44, 0x55])

    def __init__(s):
        s.fw, s.up, s.eps, s.wmi = bytearray(), False, 0, None
        s.regs = {0x4020: 0x140 << 12 | 0x1FF}
        e = [0] * (64 + 188)
        e[0] = 0xA55A
        for i, v in {0: 376, 2: 0xE00D, 4: 0x37, 6: 0x2200, 7: 0x4433, 8: 0x6655, 9: 0x0101}.items(): e[64 + i] = v
        x = 0
        for v in e[64:]: x ^= v
        e[65] = ~x & 0xFFFF
        s.eeprom = e

    def load(s, req, val, data):
        # Un firmware già acceso non ne prende un altro.
        if s.up: return None
        if req == 0x30:
            if (val << 8) - 0x501000 != len(s.fw): die("firmware fuori posto")
            s.fw += data
        else:
            if bytes(s.fw) != open(sys.argv[3], "rb").read(): die("firmware diverso")
            say("firmware intero,", len(s.fw), "byte"); s.up = True
            s.say(0, struct.pack(">HHHBB", 1, 33, 1536, 22, 0))
        return b""

    def say(s, ep, b):
        interrupt(0x83, bytes([ep, 0]) + struct.pack(">H", len(b)) + bytes(4) + b)

    def read(s, r):
        if 0x2000 <= r < 0x3000:
            i = r - 0x2000 >> 2
            s.regs[0x407C] = s.eeprom[i] if i < len(s.eeprom) else 0xFFFF
            return s.regs[0x407C]
        return s.regs.get(r, 0)

    def command(s, b):
        if b == b"\xff" * 4:
            say("firmware riavviato"); s.__init__(); return
        if not s.up: die("comando prima del firmware")
        ep, n = b[0], struct.unpack(">H", b[2:4])[0]
        m = b[8:8 + n]
        if len(m) != n: die("messaggio HTC corto")
        if ep == 0:
            k, svc = struct.unpack(">HH", (m + b"\0\0")[:4])
            if k == 2:
                s.eps += 1
                if svc == 0x100: s.wmi = s.eps
                s.say(0, struct.pack(">HHBBHH", 3, svc, 0, s.eps, 1500, 0))
            return
        if ep != s.wmi: die(f"canale {ep}")
        cmd, seq = struct.unpack(">HH", m[:4]); m = m[4:]; r = b"\0"
        if cmd == 3: r = bytes([0, 1, 0, 4])
        if cmd == 0x14: r = b"".join(struct.pack(">I", s.read(x)) for (x,) in struct.iter_unpack(">I", m))
        if cmd == 0x15:
            for x, v in struct.iter_unpack(">II", m):
                s.regs[x] = v & ~3 if x == 0x9860 else v
                if x == 0x7040 and v == 1: s.regs[0x7044] = 2
        s.say(ep, struct.pack(">HH", cmd, seq) + r)

    def air(s, b):
        """Un frame 802.11 mandato: risposte dell'AP."""
        n, tag = struct.unpack("<HH", b[:4])
        if tag != 0x697E or n != len(b) - 4: die("flusso TX")
        f = b[4 + 8 + 8:]
        ap = lambda t, body, who=s.AP: bytes([t, 0, 0, 0]) + s.OWN + who + who + b"\0\0" + body
        net = lambda name, ch, who: ap(0x50, bytes(8) + struct.pack("<HH", 100, 1) + bytes([0, len(name)]) + name + bytes([1, 4, 2, 4, 11, 22, 3, 1, ch]), who)
        if f[0] == 0x40: s.hear(net(b"Casa", 6, s.AP), net(b"Officina", 11, bytes([2, 0, 0, 0, 0, 9])))
        if f[0] == 0xB0: s.hear(ap(0xB0, struct.pack("<HHH", 0, 2, 0)))
        if f[0] == 0x00: say("associazione chiesta"); s.hear(ap(0x10, struct.pack("<HHH", 1, 0, 0xC001) + bytes([1, 4, 2, 4, 11, 22])))

    def hear(s, *frames):
        out = b""
        for f in frames:
            f += b"\xde\xad\xbe\xef"
            st = bytes(8) + struct.pack(">H", len(f)) + bytes([0, 0, 40]) + bytes(7) + b"\x1b" + bytes(19)
            p = bytes([6, 0]) + struct.pack(">H", len(st + f)) + bytes(4) + st + f
            out += bytes(-len(out) % 4) + struct.pack("<HH", len(p), 0x4E00) + p
        rx.append(out)

chip = Chip() if WIFI else None

def control(req, typ, val, data):
    if (typ, req) == (0x80, 6):
        k, i = val >> 8, val & 255
        if k == 1: return DEVICE
        if k == 2 and i == 0: return CONFIG
        if k == 3 and i < len(NAMES):
            t = NAMES[i].encode("utf-16le") if i else b"\x09\x04"
            return bytes([len(t) + 2, 3]) + t
        return None
    if WIFI and typ == 0x40 and req in (0x30, 0x31): return chip.load(req, val, data)
    if not WIFI and (typ, req) == (0x20, 0): hci(data); return b""
    return None

def packet(k, id, b):
    global ready, cfg, open_
    if k == 0:
        send(0, 0, b"usb-radio-finta".ljust(64, b"\0"), struct.pack("<I", 1 << 1 | 1 << 4 | 1 << 5 | 1 << 6)); ready = True
    elif k in (6, 7):
        if k == 6: cfg = b[0]; say("configurazione", cfg); tables()
        send(8, id, bytes([0, cfg]))
    elif k == 9: send(11, id, bytes([0, b[0], b[1]]))
    elif k == 10: send(11, id, bytes([0, b[0], 0]))
    elif k in (15, 16): open_ = k == 15; send(17, id, bytes([0, b[0]])); flush()
    elif k == 21:
        waits[:] = [w for w in waits if w[0] != id]
        send(101, id, struct.pack("<BBHIH", 0x82, 1, 0, 0, 0))
    elif k == 100:
        e, req, typ, _, val, idx, n = struct.unpack("<BBBBHHH", b[:10])
        r = control(req, typ, val, b[10:])
        r = None if r is None else r[:n]
        size = n if typ < 0x80 and r is not None else len(r or b"")
        send(100, id, struct.pack("<BBBBHHH", e, req, typ, 4 if r is None else 0, val, idx, size), r or b"")
    elif k == 101:
        e, _, n, _, hi = struct.unpack("<BBHIH", b[:10])
        if e & 0x80: waits.append((id, n | hi << 16))
        else:
            chip.air(b[10:]); send(101, id, struct.pack("<BBHIH", e, 0, n, 0, hi))
    elif k == 103:
        e, _, n = struct.unpack("<BBH", b[:4])
        send(103, id, struct.pack("<BBH", e, 0, n)); chip.command(b[4:])

try:
    while True:
        if ready and want != plugged:
            plugged = want
            waits.clear(); rx.clear(); held.clear(); cfg, open_ = 0, False
            if want:
                if WIFI: chip.__init__()
                tables(); send(1, 0, struct.pack("<BBBBHHH", SPEED, *CLASS, VID, PID, 0x108))
            else: send(2, 0)
            say("attaccata" if want else "staccata")
        if select.select([io], [], [], 0.05)[0]:
            d = io.recv(1 << 16)
            if not d: break
            buf += d
            while len(buf) >= (h := 16 if ready else 12):
                k, n, id = struct.unpack("<IIQ" if h == 16 else "<III", buf[:h])
                if len(buf) < h + n: break
                p, buf = buf[h:h + n], buf[h + n:]
                packet(k, id, p)
        while waits and rx:
            (id, _), b = waits.pop(0), rx.pop(0)
            send(101, id, struct.pack("<BBHIH", 0x82, 0, len(b), 0, 0), b)
except (BrokenPipeError, ConnectionResetError, KeyboardInterrupt):
    pass
