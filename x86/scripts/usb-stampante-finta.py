#!/usr/bin/env python3
"""Una stampante USB che non esiste, attaccata a QEMU col protocollo usbredir. Come quelle vere ha due
interfacce con due impostazioni: la 0 è la stampante di una volta (7/1/2), la 1 è IPP su USB (7/1/4).
Risponde da sola a Get-Printer-Attributes e Print-Job, o porta tutto a una stampante IPP di rete.
Le pagine di ogni lavoro finiscono in CARTELLA/lavoro-N.ras.

    usb-stampante-finta.py presa.sock cartella [--inoltra HOST:PORTA] [--carta BYTE] [--grigia] [--vecchia]
    qemu ... -chardev socket,id=f,path=presa.sock -device usb-redir,chardev=f
"""
import argparse, os, select, socket, struct, time

a = argparse.ArgumentParser()
a.add_argument("sock"); a.add_argument("dir")
a.add_argument("--inoltra", help="una stampante IPP vera o di prova, invece delle risposte di qui")
a.add_argument("--carta", type=int, default=0, help="nel primo lavoro, dopo tanti byte finisce la carta: non prende più niente")
a.add_argument("--grigia", action="store_true", help="solo grigi, e solo URF")
a.add_argument("--vecchia", action="store_true", help="senza IPP")
a = a.parse_args()
os.makedirs(a.dir, exist_ok=True)

NAMES = ["", "Haiku", "Stampante di prova"]
EPS = [[(0x01, 0x81), (0x02, 0x82)], [(0x03, 0x83), (0x04, 0x84)]]  # interfaccia, impostazione: uscita, ingresso
if a.vecchia: EPS = [[(0x01, 0x81)]]

def config():
    c = []
    for i, sets in enumerate(EPS):
        for alt, (o, n) in enumerate(sets):
            c += [9, 4, i, alt, 2, 7, 1, (2, 4)[alt], 0, 7, 5, o, 2, 0, 2, 0, 7, 5, n, 2, 0, 2, 0]
    return bytes([9, 2]) + struct.pack("<H", len(c) + 9) + bytes([len(EPS), 1, 0, 0xC0, 1] + c)

CONFIG = config()
DEVICE = struct.pack("<BBHBBBBHHHBBBB", 18, 1, 0x200, 0, 0, 0, 64, 0x1209, 0x0002, 0x100, 1, 2, 0, 1)
ID = b"MFG:Haiku;MDL:Prova 1284;CMD:PCL,PJL;CLS:PRINTER;"
alts = [0] * len(EPS)
ready = False
say = lambda *x: print("[stampante]", *x, flush=True)

srv = socket.socket(socket.AF_UNIX)
if os.path.exists(a.sock): os.unlink(a.sock)
srv.bind(a.sock); srv.listen(1)
io = srv.accept()[0]
net = None

def send(kind, id, body=b"", data=b""):
    io.sendall(struct.pack("<IIQ" if ready else "<III", kind, len(body) + len(data), id) + body + data)

def tables():
    """Interfacce ed endpoint come sono adesso, nel formato di usbredir."""
    iface, cls, sub, proto = [bytearray(32) for _ in range(4)]
    kind, every, owner, size = bytearray(b"\xff" * 32), bytearray(32), bytearray(32), [0] * 32
    kind[0] = kind[16] = 0
    for i, sets in enumerate(EPS):
        iface[i], cls[i], sub[i], proto[i] = i, 7, 1, (2, 4)[alts[i]]
        for e in sets[alts[i]]:
            x = (e & 0x80) >> 3 | e & 15
            kind[x], owner[x], size[x] = 2, i, 512
    send(4, 0, struct.pack("<I", len(EPS)) + iface + cls + sub + proto)
    send(5, 0, bytes(kind + every + owner) + struct.pack("<32H", *size))

def control(req, typ, val, idx, n):
    if (typ, req) == (0x80, 6):
        k, i = val >> 8, val & 255
        if k == 1: return DEVICE
        if k == 2 and i == 0: return CONFIG
        if k == 3 and i < len(NAMES):
            s = NAMES[i].encode("utf-16le") if i else b"\x09\x04"
            return bytes([len(s) + 2, 3]) + s
        return None
    if (typ, req) == (0xA1, 0): return struct.pack(">H", len(ID) + 2) + ID
    if typ & 0x60 == 0x40: say("RICHIESTA VENDOR", hex(typ), req)
    return b"" if typ == 0 else None

# ---- IPP, quanto basta (RFC 8010) ----
def attr(tag, name, *vals):
    r = b""
    for k, v in enumerate(vals):
        n = name.encode() if k == 0 else b""
        r += bytes([tag]) + struct.pack(">H", len(n)) + n + struct.pack(">H", len(v)) + v
    return r

def ipp(op, body):
    r = b"\x02\x00\x00\x00" + body[4:8] + b"\x01" + attr(0x47, "attributes-charset", b"utf-8") + attr(0x48, "attributes-natural-language", b"en")
    if op == 0x0B:
        dpi = lambda d: struct.pack(">IIB", d, d, 3)
        r += b"\x04" + attr(0x42, "printer-make-and-model", b"Haiku Prova 3000") + attr(0x23, "printer-state", struct.pack(">I", 3))
        if a.grigia:
            r += attr(0x49, "document-format-supported", b"application/octet-stream", b"image/urf") + attr(0x44, "urf-supported", b"V1.4", b"W8", b"RS300-600")
        else:
            r += attr(0x49, "document-format-supported", b"image/pwg-raster", b"image/jpeg") + attr(0x44, "pwg-raster-document-type-supported", b"black_1", b"sgray_8", b"srgb_8")
            r += attr(0x32, "pwg-raster-document-resolution-supported", dpi(300), dpi(600))
        r += attr(0x22, "color-supported", bytes([not a.grigia]))
    elif op == 2:
        r += b"\x02" + attr(0x21, "job-id", struct.pack(">I", 1)) + attr(0x23, "job-state", struct.pack(">I", 9))
    return r + b"\x03"

def end_of_attrs(b):
    """Dove comincia il documento dopo gli attributi."""
    i = 8
    while b[i] != 3:
        i += 1
        while b[i] > 0x0F:
            i += 1
            for _ in range(2): i += 2 + struct.unpack(">H", b[i:i + 2])[0]
    return i + 1

rx, jobs = b"", 0

def body(b):
    """Il corpo di una richiesta HTTP intera e quanti byte occupa; None se ne manca."""
    h = b.find(b"\r\n\r\n")
    if h < 0: return None
    head = b[:h].decode().lower(); h += 4
    if "transfer-encoding: chunked" not in head:
        n = int(head.split("content-length:")[1].split("\r\n")[0])
        return (b[h:h + n], h + n) if len(b) >= h + n else None
    if not b.endswith(b"0\r\n\r\n"): return None
    out = bytearray()
    while True:
        e = b.find(b"\r\n", h)
        if e < 0: return None
        n = int(b[h:e], 16); h = e + 2
        if len(b) < h + n + 2: return None
        if n == 0: return bytes(out), h + 2
        out += b[h:h + n]; h += n + 2

def heard(d):
    """Byte arrivati sul canale IPP."""
    global rx, jobs, net
    if a.inoltra:
        if net is None:
            h, p = a.inoltra.split(":"); net = socket.create_connection((h, int(p)))
        net.sendall(d)
        return
    rx += d
    while (r := body(rx)):
        b, used = r; rx = rx[used:]
        op = struct.unpack(">H", b[2:4])[0]
        if op == 2:
            jobs += 1
            doc = b[end_of_attrs(b):]
            open(os.path.join(a.dir, f"lavoro-{jobs}.ras"), "wb").write(doc)
            open(os.path.join(a.dir, f"lavoro-{jobs}.ipp"), "wb").write(b[:end_of_attrs(b)])
            say(f"lavoro {jobs}: {len(doc)} byte")
        else:
            say("operazione", hex(op))
        r = ipp(op, b)
        answer(b"HTTP/1.1 200 OK\r\nContent-Type: application/ipp\r\nTransfer-Encoding: chunked\r\n\r\n" + b"%x\r\n" % len(r) + r + b"\r\n0\r\n\r\n")

todo, waits, held, taken = b"", [], [], 0

def answer(d=b""):
    """Risponde alle letture che aspettano, un pacchetto alla volta."""
    global todo
    todo += d
    while todo and waits:
        id, ep, n = waits.pop(0)
        d, todo = todo[:n], todo[n:]
        send(101, id, struct.pack("<BBHIH", ep, 0, len(d), 0, 0), d)

def packet(kind, id, b):
    global ready, rx, todo, net, taken
    if kind == 0:
        send(0, 0, b"stampante-finta".ljust(64, b"\0"), struct.pack("<I", 1 << 1 | 1 << 4 | 1 << 5 | 1 << 6)); ready = True
        tables()
        send(1, 0, struct.pack("<BBBBHHH", 2, 0, 0, 0, 0x1209, 0x0002, 0x100)); say("attaccata")
    elif kind in (6, 7):
        tables(); send(8, id, bytes([0, 1]))
    elif kind == 9:
        alts[b[0]] = b[1]
        # Cambiare impostazione ricomincia da capo il canale.
        rx = todo = b""
        if net: net.close(); net = None
        if held: a.carta = 0; held.clear()
        tables(); send(11, id, bytes([0, b[0], b[1]])); say("interfaccia", b[0], "impostazione", b[1])
    elif kind == 10:
        send(11, id, bytes([0, b[0], alts[b[0]]]))
    elif kind == 21:
        for k, w in enumerate(waits):
            if w[0] == id:
                waits.pop(k); send(101, id, struct.pack("<BBHIH", w[1], 1, 0, 0, 0)); break
        if id in held: send(101, id, struct.pack("<BBHIH", 0x02, 1, 0, 0, 0))
    elif kind == 100:
        ep, req, typ, _, val, idx, n = struct.unpack("<BBBBHHH", b[:10])
        r = control(req, typ, val, idx, n)
        r = None if r is None else r[:n]
        send(100, id, struct.pack("<BBBBHHH", ep, req, typ, 4 if r is None else 0, val, idx, len(r or b"")), r or b"")
    elif kind == 101:
        ep, _, lo, _, hi = struct.unpack("<BBHIH", b[:10])
        if ep & 0x80:
            waits.append((id, ep, hi << 16 | lo)); answer()
            return
        d = b[10:]; taken += len(d)
        if a.carta and taken > a.carta:
            if not held: say("carta finita")
            held.append(id)
            return
        send(101, id, struct.pack("<BBHIH", ep, 0, len(d) & 0xFFFF, 0, len(d) >> 16))
        if (ep, alts[(ep - 1) // 2]) in ((0x02, 1), (0x04, 1)): heard(d)
        else: say(f"{len(d)} byte sul canale vecchio {ep:#x}")

buf = b""
try:
    while True:
        r = select.select([io] + ([net] if net else []), [], [], 1)[0]
        if net and net in r:
            d = net.recv(1 << 16)
            if d: answer(d)
            else: net.close(); net = None
        if io in r:
            b = io.recv(1 << 18)
            if not b: break
            buf += b
            while len(buf) >= (h := 16 if ready else 12):  # dopo i saluti i numeri sono a 64 bit
                kind, n, id = struct.unpack("<IIQ" if h == 16 else "<III", buf[:h])
                if len(buf) < h + n: break
                b = buf[h:h + n]; buf = buf[h + n:]
                packet(kind, id, b)
except (BrokenPipeError, ConnectionResetError, KeyboardInterrupt):
    pass
